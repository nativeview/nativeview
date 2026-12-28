package io.github.nativeview.modules.textinput

import android.text.InputType
import android.text.SpannableString
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.FrameLayout
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestScene
import io.github.nativeview.android.isEvent
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.AutofillHint
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputKind
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

/** Full Robolectric verification of [NvTextInputAndroidComponent] mounted through [NvSceneRenderer]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvTextInputAndroidComponentTest {
    private lateinit var root: FrameLayout
    private lateinit var renderer: NvSceneRenderer
    private lateinit var host: RecordingHost

    private class RecordingHost : FrameHost {
        val rings = ArrayList<EventRingReader>()
        var synchronous = false
        var answer: (() -> Unit)? = null
        var disposition: Int = io.github.nativeview.host.generated.NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH

        override fun send(writer: FrameHost.EventWriter): Int {
            val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
            writer.write(ring)
            rings.add(EventRingReader().attach(ring.buffer().array().copyOf(ring.length())))
            answer?.invoke()
            return 0
        }

        override fun sendEx(writer: FrameHost.EventWriter, outDisposition: IntArray?): Int {
            val st = send(writer)
            if (outDisposition != null && outDisposition.isNotEmpty()) outDisposition[0] = disposition
            return st
        }

        override fun dispatchesSynchronously(): Boolean = synchronous
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = 0
        override fun pressHit(x: Float, y: Float): Long = 0L
        override fun resource(id: Int): ByteBuffer? = null
        override fun resourceKind(): Key64 = Key64.ZERO
    }

    @Before
    fun setUp() {
        val context = RuntimeEnvironment.getApplication()
        root = FrameLayout(context)
        renderer = NvSceneRenderer(context, root, 1f)
        renderer.registerComponent(NvTextInputAndroidComponent())
        host = RecordingHost()
    }

    private fun scene(frameId: Long, epoch: Int = 0, value: String = "draft", valueGen: Int = 0): TestScene {
        val s = TestScene(frameId = frameId, epoch = epoch)
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(4, 2, 10f, 50f, 200f, 40f)
        val inp = s.table(TextInput.KEY, TextInput.WORDS)
        s.set(inp, 4, TextInput.VALUE, value)
        if (valueGen != 0) s.set(inp, 4, TextInput.VALUE_GEN, valueGen)
        return s
    }

    private fun apply(s: TestScene) = renderer.apply(s.reader(), host)
    private fun edit(s: TestScene): EditText = renderer.viewOf(s.id(4)) as EditText

    @Test
    fun localAppRejectTransformAcceptAndPairedEchoSuppression() {
        val s = scene(1)
        apply(s)
        val edit = edit(s)
        host.synchronous = true
        edit.setText("draftx")
        assertEquals("rejected: the app kept its value", "draft", edit.text.toString())

        host.answer = {
            apply(scene(2, value = "DRAFTY").also { it.dirty = intArrayOf(4) })
        }
        edit.setText("drafty")
        assertEquals("transformed synchronously within send", "DRAFTY", edit.text.toString())

        host.answer = null
        host.synchronous = false
        edit.setText("typed")
        assertEquals("paired: typing stays while awaiting echo", "typed", edit.text.toString())
        // Stale frame with old app value must not clobber in-flight paired typing.
        apply(scene(3, value = "DRAFTY").also { it.dirty = intArrayOf(4) })
        assertEquals("stale app frame keeps paired typing", "typed", edit.text.toString())
        // Echo of typed value clears in-flight queue without clobbering newer typing.
        edit.setText("typed2")
        apply(scene(4, value = "typed").also { it.dirty = intArrayOf(4) })
        assertEquals("late echo of earlier typing must not clobber newer typing", "typed2", edit.text.toString())
        assertEquals(4, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })
    }

    @Test
    fun valueGenForcesControlledResetEvenWhenStringMatches() {
        val s1 = scene(1, value = "hello", valueGen = 1)
        apply(s1)
        val edit = edit(s1)
        host.synchronous = false
        edit.setText("hello-local")
        assertEquals("hello-local", edit.text.toString())

        // Same string "hello" but bumped value_gen forces widget reset.
        val s2 = scene(2, value = "hello", valueGen = 2).also { it.dirty = intArrayOf(4) }
        apply(s2)
        assertEquals("value_gen bump resets widget", "hello", edit.text.toString())
    }

    @Test
    fun secureInputsAreMaskedForEveryKind() {
        val number = InputType.TYPE_CLASS_NUMBER
        val password = InputType.TYPE_NUMBER_VARIATION_PASSWORD
        val s = scene(1)
        val inp = s.table(TextInput.KEY, TextInput.WORDS)
        s.set(inp, 4, TextInput.SECURE, 1).set(inp, 4, TextInput.INPUT_KIND, InputKind.TEL)
        apply(s)
        val edit = edit(s)
        assertEquals(number or password, edit.inputType)
        assertTrue("digits are masked", edit.transformationMethod is android.text.method.PasswordTransformationMethod)
    }

    @Test
    fun hardwareEnterAndImeActionsSubmitExactlyOnce() {
        assertTrue(NvTextInputAndroidComponent.isSubmit(EditorInfo.IME_ACTION_DONE, null))
        assertFalse(NvTextInputAndroidComponent.isSubmit(EditorInfo.IME_NULL, null))
        assertTrue(NvTextInputAndroidComponent.isSubmit(EditorInfo.IME_NULL, KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER)))
        assertFalse(NvTextInputAndroidComponent.isSubmit(EditorInfo.IME_NULL, KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER)))
        assertFalse(NvTextInputAndroidComponent.isSubmit(EditorInfo.IME_NULL, KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A)))

        val s = scene(1)
        apply(s)
        val edit = edit(s)
        edit.onEditorAction(EditorInfo.IME_ACTION_DONE)
        val submits = host.rings.filter { it.isEvent(TextInput.KEY, TextInput.Event.SUBMIT) }
        assertEquals(1, submits.size)
        assertEquals(s.id(4), submits.last().node(0))
        assertEquals("draft", submits.last().text(0))
    }

    @Test
    fun appRewritesKeepCaretAndSurrogatesAreRepaired() {
        val s = scene(1)
        apply(s)
        val edit = edit(s)
        edit.setSelection(2)
        apply(scene(2, value = "DRAFT").also { it.dirty = intArrayOf(4) })
        assertEquals("DRAFT", edit.text.toString())
        assertEquals(2, edit.selectionStart)
        assertTrue("renderer writes are not text changes", host.rings.none { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })

        edit.setText("typed\uD83D")
        val typed = host.rings.last { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) }
        assertEquals(8, typed.bytesLen(0))
        assertEquals("typed\uFFFD", typed.text(0))
    }

    @Test
    fun allSixteenAutofillHintsUnsetAndOffApplyCorrectImportance() {
        val expected = listOf(
            AutofillHint.NAME to View.AUTOFILL_HINT_NAME,
            AutofillHint.GIVEN_NAME to "personGivenName",
            AutofillHint.FAMILY_NAME to "personFamilyName",
            AutofillHint.EMAIL to View.AUTOFILL_HINT_EMAIL_ADDRESS,
            AutofillHint.USERNAME to View.AUTOFILL_HINT_USERNAME,
            AutofillHint.CURRENT_PASSWORD to View.AUTOFILL_HINT_PASSWORD,
            AutofillHint.NEW_PASSWORD to "newPassword",
            AutofillHint.ONE_TIME_CODE to "smsOTPCode",
            AutofillHint.TEL to View.AUTOFILL_HINT_PHONE,
            AutofillHint.STREET_ADDRESS to "streetAddress",
            AutofillHint.POSTAL_CODE to View.AUTOFILL_HINT_POSTAL_CODE,
            AutofillHint.COUNTRY to "addressCountry",
            AutofillHint.CC_NUMBER to View.AUTOFILL_HINT_CREDIT_CARD_NUMBER,
            AutofillHint.CC_EXP to View.AUTOFILL_HINT_CREDIT_CARD_EXPIRATION_DATE,
            AutofillHint.CC_CSC to View.AUTOFILL_HINT_CREDIT_CARD_SECURITY_CODE,
        )
        var frame = 1L
        val unset = scene(frame++)
        apply(unset)
        val edit = edit(unset)
        assertEquals(View.IMPORTANT_FOR_AUTOFILL_AUTO, edit.importantForAutofill)
        assertNull(edit.autofillHints)

        val off = scene(frame++).also {
            it.set(it.table(TextInput.KEY, TextInput.WORDS), 4, TextInput.AUTOFILL, AutofillHint.OFF)
            it.dirty = intArrayOf(4)
        }
        apply(off)
        assertEquals(View.IMPORTANT_FOR_AUTOFILL_NO, edit.importantForAutofill)
        assertNull(edit.autofillHints)

        for ((hint, expectedStr) in expected) {
            val next = scene(frame++).also {
                it.set(it.table(TextInput.KEY, TextInput.WORDS), 4, TextInput.AUTOFILL, hint)
                it.dirty = intArrayOf(4)
            }
            apply(next)
            assertEquals("hint=$hint importance", View.IMPORTANT_FOR_AUTOFILL_YES, edit.importantForAutofill)
            assertEquals("hint=$hint value", listOf(expectedStr), edit.autofillHints?.toList())
        }
    }

    @Test
    fun multilineReadOnlyPlaceholderAndGraphemeMaxLengthApply() {
        val s1 = scene(1, value = "").also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            it.set(inp, 4, TextInput.PLACEHOLDER, "Search...")
            it.set(inp, 4, TextInput.INPUT_MODE, InputMode.SEARCH)
            it.set(inp, 4, TextInput.MAX_LENGTH, 6)
            it.set(inp, 4, TextInput.READ_ONLY, 1)
        }
        apply(s1)
        val edit = edit(s1)
        assertEquals("Search...", edit.hint.toString())
        assertEquals(EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_EXTRACT_UI, edit.imeOptions)
        assertNull("readOnly clears keyListener", edit.keyListener)
        assertEquals(1, edit.filters.size)
        assertEquals(6, (edit.filters[0] as NvEditText.GraphemeLengthFilter).max)

        edit.setText("12345678")
        assertEquals("123456", edit.text.toString())
        val zwj = "\uD83D\uDC68\u200D\uD83D\uDC69\u200D\uD83D\uDC67"
        val sixGraphemes = "$zwj$zwj${zwj}abc"
        edit.setText("$sixGraphemes$zwj")
        assertEquals(sixGraphemes, edit.text.toString())

        val composing = SpannableString("にほんごとてもながい")
        BaseInputConnection.setComposingSpans(composing)
        assertNull(edit.filters[0].filter(composing, 0, composing.length, edit.text, 0, edit.text.length))

        val s2 = scene(2, value = "").also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            it.set(inp, 4, TextInput.MULTILINE, 1)
            it.set(inp, 4, TextInput.READ_ONLY, 0)
            it.dirty = intArrayOf(4)
        }
        apply(s2)
        assertEquals(0, edit.filters.size)
        assertNotNull("clearing readOnly restores keyListener", edit.keyListener)
        assertTrue((edit.inputType and InputType.TYPE_TEXT_FLAG_MULTI_LINE) != 0)
        assertEquals(EditorInfo.IME_ACTION_NONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI, edit.imeOptions)
        assertNull(edit.hint)
    }

    @Test
    fun gboardComposingClampsOnFinishSubmitBlurAndEmitsCompositionEvents() {
        val allComp = TextInput.Listeners.COMPOSITION_START or TextInput.Listeners.COMPOSITION_UPDATE or TextInput.Listeners.COMPOSITION_END
        val s1 = scene(1, value = "").also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            it.set(inp, 4, TextInput.MAX_LENGTH, 4)
            it.setEvents(inp, 4, TextInput.EVENTS_WORD, allComp)
        }
        apply(s1)
        val edit = edit(s1)
        val ic = edit.onCreateInputConnection(EditorInfo()) ?: BaseInputConnection(edit, true)

        assertTrue(ic.setComposingText("hello", 1))
        assertTrue(ic.setComposingText("helloworld", 1))
        assertEquals("helloworld", edit.text.toString())
        assertTrue(host.rings.none { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })
        assertTrue(host.rings.any { it.isEvent(TextInput.KEY, TextInput.Event.COMPOSITION_START) && it.text(0) == "hello" })
        assertTrue(host.rings.any { it.isEvent(TextInput.KEY, TextInput.Event.COMPOSITION_UPDATE) && it.text(0) == "helloworld" })

        assertTrue(ic.finishComposingText())
        assertEquals("hell", edit.text.toString())
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })
        assertEquals("hell", host.rings.last { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) }.text(0))
        assertTrue(host.rings.any { it.isEvent(TextInput.KEY, TextInput.Event.COMPOSITION_END) })

        edit.onEditorAction(EditorInfo.IME_ACTION_DONE)
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SUBMIT) })
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })

        // Direct submit & blur while composing flush and clamp.
        edit.setText("")
        host.rings.clear()
        assertTrue(ic.setComposingText("abcdefgh", 1))
        edit.onEditorAction(EditorInfo.IME_ACTION_DONE)
        assertEquals("abcd", edit.text.toString())
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SUBMIT) })

        edit.setText("")
        host.rings.clear()
        assertTrue(ic.setComposingText("wxyz1234", 1))
        edit.onFocusChangeListener?.onFocusChange(edit, false)
        assertEquals("wxyz", edit.text.toString())
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })
        assertTrue(host.rings.last().isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_BLUR))
    }

    @Test
    fun focusBlurAndUnmountEpochCleanup() {
        val s1 = scene(1)
        apply(s1)
        val firstEdit = edit(s1)
        val nodeId = s1.id(4)

        assertTrue(renderer.focusNode(nodeId))
        assertTrue(renderer.blurNode(nodeId))
        firstEdit.onFocusChangeListener?.onFocusChange(firstEdit, true)
        firstEdit.onFocusChangeListener?.onFocusChange(firstEdit, false)
        assertTrue(host.rings.any { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_FOCUS) })
        assertTrue(host.rings.any { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_BLUR) })

        // New scene epoch drops old EditText and clears listeners so stale edits emit nothing.
        host.rings.clear()
        val s2 = scene(2, epoch = 1)
        apply(s2)
        val secondEdit = edit(s2)
        assertNotSame(firstEdit, secondEdit)
        assertNull(firstEdit.parent)
        firstEdit.setText("orphan")
        assertTrue("unmounted EditText emits zero events", host.rings.isEmpty())
    }

    @Test
    fun abaUnrelatedFrameEchoDoesNotClobberNewerTyping() {
        val s1 = scene(1, value = "A")
        apply(s1)
        val edit = edit(s1)
        host.synchronous = false

        edit.setText("B")
        edit.setText("A")
        // Unrelated dirty frame carrying unchanged appValue "A" must NOT evict ["B", "A"].
        apply(scene(2, value = "A").also { it.dirty = intArrayOf(4) })
        assertEquals("A", edit.text.toString())
        // Delayed echo of "B" must be absorbed without clobbering "A".
        apply(scene(3, value = "B").also { it.dirty = intArrayOf(4) })
        assertEquals("A", edit.text.toString())
        // Echo of "A" absorbed.
        apply(scene(4, value = "A").also { it.dirty = intArrayOf(4) })
        assertEquals("A", edit.text.toString())
        // Genuine external change applies.
        apply(scene(5, value = "C").also { it.dirty = intArrayOf(4) })
        assertEquals("C", edit.text.toString())
    }

    @Test
    fun valueGenResetDuringActiveImeCompositionReplaysOnCancel() {
        val s1 = scene(1, value = "base", valueGen = 1)
        apply(s1)
        val edit = edit(s1)
        host.synchronous = false
        val ic = edit.onCreateInputConnection(EditorInfo()) ?: BaseInputConnection(edit, true)

        edit.setText("local")
        edit.setSelection(5)
        assertTrue(ic.setComposingText("pre", 1))
        assertEquals("localpre", edit.text.toString())

        // App bumps value_gen to reset back to "base" while IME composition is active.
        apply(scene(2, value = "base", valueGen = 2).also { it.dirty = intArrayOf(4) })
        assertEquals("active composing text must not be clobbered mid-composition", "localpre", edit.text.toString())

        // Cancelling composition back to "local" replays the deferred value_gen reset.
        assertTrue(ic.setComposingText("", 1))
        assertTrue(ic.finishComposingText())
        assertEquals("deferred value_gen reset replays on cancel", "base", edit.text.toString())
    }

    @Test
    fun interactionDisabledTogglesEditTextEnabledState() {
        val s1 = scene(1, value = "locked").also {
            val inter = it.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            it.set(inter, 4, NvTables.Interaction.DISABLED, 1)
        }
        apply(s1)
        val edit = edit(s1)
        assertFalse("Interaction.DISABLED disables EditText", edit.isEnabled)

        val s2 = scene(2, value = "unlocked").also {
            val inter = it.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            it.set(inter, 4, NvTables.Interaction.DISABLED, 0)
            it.dirty = intArrayOf(4)
        }
        apply(s2)
        assertTrue("clearing Interaction.DISABLED re-enables EditText", edit.isEnabled)
    }

    @Test
    fun forcedCompositionEndEmitsOnlyComposingSliceNotPrefix() {
        val allComp = TextInput.Listeners.COMPOSITION_START or TextInput.Listeners.COMPOSITION_UPDATE or TextInput.Listeners.COMPOSITION_END
        val s1 = scene(1, value = "hi ").also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            it.setEvents(inp, 4, TextInput.EVENTS_WORD, allComp)
        }
        apply(s1)
        val edit = edit(s1)
        val ic = edit.onCreateInputConnection(EditorInfo()) ?: BaseInputConnection(edit, true)

        edit.setSelection(edit.text.length)
        host.rings.clear()
        assertTrue(ic.setComposingText("world", 1))
        assertEquals("hi world", edit.text.toString())

        // Forced submit while composing emits COMPOSITION_END with ONLY "world", not "hi world".
        edit.onEditorAction(EditorInfo.IME_ACTION_DONE)
        val compEnds = host.rings.filter { it.isEvent(TextInput.KEY, TextInput.Event.COMPOSITION_END) }
        assertEquals(1, compEnds.size)
        assertEquals("world", compEnds.single().text(0))
        assertEquals("hi world", host.rings.last { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) }.text(0))
        assertEquals("hi world", host.rings.last { it.isEvent(TextInput.KEY, TextInput.Event.SUBMIT) }.text(0))

        // Blur while composing with prefix also emits ONLY the composing slice.
        host.rings.clear()
        edit.setSelection(edit.text.length)
        assertTrue(ic.setComposingText("!", 1))
        edit.onFocusChangeListener?.onFocusChange(edit, false)
        val blurEnds = host.rings.filter { it.isEvent(TextInput.KEY, TextInput.Event.COMPOSITION_END) }
        assertEquals(1, blurEnds.size)
        assertEquals("!", blurEnds.single().text(0))
    }

    @Test
    fun inheritedTypographyDeltaResyncsTextInputViaWatchesTypography() {
        val s1 = scene(1, value = "styled").also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(typo, 2, NvTables.Typography.FONT_SIZE, 14f)
        }
        apply(s1)
        val edit = edit(s1)
        assertEquals(14f, edit.textSize, 0.5f)

        // Delta frame marks only ancestor container node 2 dirty (NOT node 4): watchesTypography() must re-sync node 4.
        val s2 = scene(2, value = "styled").also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(typo, 2, NvTables.Typography.FONT_SIZE, 24f)
            it.dirty = intArrayOf(2)
        }
        apply(s2)
        assertEquals(24f, edit.textSize, 0.5f)
    }

    @Test
    fun autofillOffPreservesCjkUnderlinesWhileNoSuggestionsStripsWithoutMidCompositionFlapping() {
        // 1. AutofillHint.OFF disables autofill ONLY — never forces TYPE_TEXT_FLAG_NO_SUGGESTIONS
        //    and preserves CJK IME clause-conversion UnderlineSpans.
        val s1 = scene(1, value = "").also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            it.set(inp, 4, TextInput.AUTOFILL, AutofillHint.OFF)
            it.setEvents(
                inp, 4, TextInput.EVENTS_WORD,
                TextInput.Listeners.CHANGE or TextInput.Listeners.COMPOSITION_START or
                    TextInput.Listeners.COMPOSITION_UPDATE or TextInput.Listeners.COMPOSITION_END,
            )
        }
        apply(s1)
        val edit = edit(s1) as NvEditText
        assertEquals(View.IMPORTANT_FOR_AUTOFILL_NO, edit.importantForAutofill)
        assertEquals(
            "AutofillHint.OFF must NOT force TYPE_TEXT_FLAG_NO_SUGGESTIONS",
            0,
            edit.inputType and InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
        )
        assertFalse("AutofillHint.OFF must NOT suppress CJK composing underlines", edit.isSuppressComposingUnderline)

        val ic = edit.onCreateInputConnection(EditorInfo()) ?: BaseInputConnection(edit, true)
        host.rings.clear()
        val cjk = SpannableString("にほんご")
        cjk.setSpan(
            android.text.style.UnderlineSpan(),
            0,
            cjk.length,
            android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE or android.text.Spanned.SPAN_COMPOSING,
        )
        assertTrue(ic.setComposingText(cjk, 1))
        val cjkUnderlines = edit.text!!.getSpans(0, edit.text!!.length, android.text.style.UnderlineSpan::class.java)
            .filter { (edit.text!!.getSpanFlags(it) and android.text.Spanned.SPAN_COMPOSING) != 0 }
        assertEquals("CJK clause-conversion underline preserved under AutofillHint.OFF", 1, cjkUnderlines.size)
        assertTrue(ic.finishComposingText())

        // 2. Explicit TYPE_TEXT_FLAG_NO_SUGGESTIONS strips composing UnderlineSpans cleanly across
        //    multi-step batch composition AND direct SpanWatcher updates with ZERO mid-composition
        //    COMPOSITION_END or CHANGE flapping.
        edit.setText("")
        edit.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        assertTrue(edit.isSuppressComposingUnderline)
        host.rings.clear()

        for (step in listOf("ni", "nihon", "nihongo")) {
            val preedit = SpannableString(step)
            preedit.setSpan(
                android.text.style.UnderlineSpan(),
                0,
                preedit.length,
                android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE or android.text.Spanned.SPAN_COMPOSING,
            )
            assertTrue(ic.setComposingText(preedit, 1))
            val ed = edit.text!!
            assertEquals(step, ed.toString())
            val composingUnderlines = ed.getSpans(0, ed.length, android.text.style.UnderlineSpan::class.java)
                .filter { (ed.getSpanFlags(it) and android.text.Spanned.SPAN_COMPOSING) != 0 }
            assertEquals("composing UnderlineSpans omitted when suggestions disabled", 0, composingUnderlines.size)
            assertEquals("IME composing start intact", 0, BaseInputConnection.getComposingSpanStart(ed))
            assertEquals("IME composing end intact", step.length, BaseInputConnection.getComposingSpanEnd(ed))
        }
        // Direct non-batch composing UnderlineSpan addition must defer stripping off SpanWatcher cleanly.
        val ed = edit.text!!
        ed.setSpan(
            android.text.style.UnderlineSpan(),
            0,
            ed.length,
            android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE or android.text.Spanned.SPAN_COMPOSING,
        )
        org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
        val afterDeferred = ed.getSpans(0, ed.length, android.text.style.UnderlineSpan::class.java)
            .filter { (ed.getSpanFlags(it) and android.text.Spanned.SPAN_COMPOSING) != 0 }
        assertEquals("deferred strip clears direct composing UnderlineSpan without re-entrancy", 0, afterDeferred.size)
        assertEquals(0, BaseInputConnection.getComposingSpanStart(ed))
        assertEquals("nihongo".length, BaseInputConnection.getComposingSpanEnd(ed))

        // Verify ZERO spurious COMPOSITION_END or CHANGE events mid-composition!
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.COMPOSITION_START) })
        assertEquals(2, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.COMPOSITION_UPDATE) })
        assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.COMPOSITION_END) })
        assertEquals(0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })

        // Non-composing UnderlineSpans are left untouched.
        ed.setSpan(android.text.style.UnderlineSpan(), 0, 2, android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        assertEquals(1, ed.getSpans(0, ed.length, android.text.style.UnderlineSpan::class.java).size)

        // Finishing composition commits text and emits exactly 1 COMPOSITION_END + 1 CHANGE.
        assertTrue(ic.finishComposingText())
        assertTrue(BaseInputConnection.getComposingSpanStart(ed) < 0)
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.COMPOSITION_END) })
        assertEquals(1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) })
        assertEquals("nihongo", host.rings.last { it.isEvent(TextInput.KEY, TextInput.Event.CHANGE) }.text(0))

        // 3. Secure password input disables personalized IME learning on API 26+.
        val s2 = scene(2, value = "secret").also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            it.set(inp, 4, TextInput.SECURE, 1)
            it.dirty = intArrayOf(4)
        }
        apply(s2)
        assertTrue(
            "secure field disables personalized IME learning",
            (edit.imeOptions and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING) != 0,
        )
    }

    @Test
    fun keyDownPreventDefaultInterceptsTabEnterCtrlZAndRespectsImeComposing() {
        val s = scene(1, value = "hello")
        apply(s)
        val edit = edit(s)
        val prevent = io.github.nativeview.host.generated.NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT
        val pass = io.github.nativeview.host.generated.NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH

        // 1. Prevented Tab, Shift+Tab, Enter, and Ctrl+Z are consumed before EditText default handling.
        host.disposition = prevent
        val tabDown = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)
        assertTrue("prevented Tab consumed by dispatchKeyEvent", edit.dispatchKeyEvent(tabDown))
        val shiftTab = KeyEvent(0L, 0L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB, 0, KeyEvent.META_SHIFT_ON)
        assertTrue("prevented Shift+Tab consumed", edit.dispatchKeyEvent(shiftTab))
        val enterDown = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER)
        assertTrue("prevented Enter consumed without Submit", edit.dispatchKeyEvent(enterDown))
        assertEquals("prevented Enter must not emit Submit", 0, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SUBMIT) })
        val ctrlZ = KeyEvent(0L, 0L, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_Z, 0, KeyEvent.META_CTRL_ON)
        assertTrue("prevented Ctrl+Z consumed", edit.dispatchKeyEvent(ctrlZ))
        val keyDowns = host.rings.filter { it.isEvent(NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN) }
        assertEquals(4, keyDowns.size)
        assertTrue("IN_TEXT_INPUT flag set", (keyDowns.last().flags(0) and NvAbi.EVENT_FLAG_IN_TEXT_INPUT) != 0)
        assertTrue("MOD_CTRL flag set", (keyDowns.last().flags(0) and NvAbi.EVENT_FLAG_MOD_CTRL) != 0)
        assertEquals("hello", edit.text.toString())

        // 2. Soft IME InputConnection.sendKeyEvent and onKeyPreIme also respect prevent_default without double-dispatch.
        val ic = edit.onCreateInputConnection(EditorInfo())
        assertNotNull(ic)
        val icEnter = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER)
        assertTrue("prevented InputConnection Enter consumed", ic!!.sendKeyEvent(icEnter))
        assertEquals(5, host.rings.count { it.isEvent(NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN) })
        val preImeTab = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)
        assertTrue("prevented onKeyPreIme Tab consumed", edit.onKeyPreIme(KeyEvent.KEYCODE_TAB, preImeTab))
        assertEquals(6, host.rings.count { it.isEvent(NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN) })

        // 3. KeyUp is never swallowed even if disposition is CONSUMED_PREVENT_DEFAULT.
        val enterUp = KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER)
        edit.dispatchKeyEvent(enterUp)
        assertEquals(1, host.rings.count { it.isEvent(NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_UP) })

        // 4. Active IME composition span NEVER swallows keys even when disposition is CONSUMED_PREVENT_DEFAULT.
        assertTrue(ic.setComposingText("ni", 1))
        val composingEnter = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER)
        val preImeSwallowed = edit.onKeyPreIme(KeyEvent.KEYCODE_ENTER, composingEnter)
        assertFalse("composing onKeyPreIme must never swallow key", preImeSwallowed)
        // Dispatching the same event afterwards must NOT double-dispatch KeyDown.
        val kdBefore = host.rings.count { it.isEvent(NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN) }
        edit.dispatchKeyEvent(composingEnter)
        assertEquals("no double-dispatch after onKeyPreIme", kdBefore, host.rings.count { it.isEvent(NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN) })
        val compKd = host.rings.last { it.isEvent(NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN) }
        assertTrue("EVENT_FLAG_COMPOSING set while composing", (compKd.flags(0) and NvAbi.EVENT_FLAG_COMPOSING) != 0)
        assertTrue(ic.finishComposingText())

        // 5. Unprevented Enter submits normally via EditText's OnEditorActionListener.
        host.disposition = pass
        val submitsBefore = host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SUBMIT) }
        val normalEnter = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER)
        edit.dispatchKeyEvent(normalEnter)
        assertEquals("unprevented Enter emits Submit", submitsBefore + 1, host.rings.count { it.isEvent(TextInput.KEY, TextInput.Event.SUBMIT) })

        // 6. Late IME InputConnection.sendKeyEvent on a disabled EditText must NOT dispatch KeyDown.
        edit.isEnabled = false
        val kdBeforeDisabled = host.rings.count { it.isEvent(NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN) }
        ic.sendKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER))
        assertEquals(kdBeforeDisabled, host.rings.count { it.isEvent(NvTables.Interaction.KEY, NvAbi.INTERACTION_EVENT_KEY_DOWN) })
    }
}
