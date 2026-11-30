package dev.nve.android

import android.text.InputType
import android.text.SpannableString
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import dev.nve.compose.isEvent
import dev.nve.host.generated.NveAbi
import dev.nve.host.generated.NveTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** `NveSceneRenderer` native text inputs: edits, masking, keys, autofill, IME modes and composition (Robolectric). */
class NveRendererTextInputTest : RendererTestBase() {
    @Test
    fun aLocalAppRejectingAnEditShowsItsValueAgainButPairedTypingStays() {
        val s = scene(1)
        apply(s)
        val edit = view(s, 4) as EditText
        host.synchronous = true
        edit.setText("draftx")
        assertEquals("rejected: the app kept its value", "draft", edit.text.toString())

        host.answer = {
            apply(scene(2).also {
                it.set(it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 4, NveTables.TextInput.VALUE, "drafty")
                it.dirty = intArrayOf(4)
            })
        }
        edit.setText("drafty")
        assertEquals("accepted within send", "drafty", edit.text.toString())

        host.answer = null
        host.synchronous = false
        edit.setText("typed")
        assertEquals("paired: the echo comes later", "typed", edit.text.toString())
        assertEquals(3, host.rings.count { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) })
    }

    @Test
    fun secureInputsAreMaskedForEveryKind() {
        val number = InputType.TYPE_CLASS_NUMBER
        val password = InputType.TYPE_NUMBER_VARIATION_PASSWORD
        val decimal = InputType.TYPE_NUMBER_FLAG_DECIMAL
        assertEquals(number or decimal, NveViewStyle.inputType(false, false, NveTables.Values.InputKind.NUMBER))
        assertEquals(number or decimal or password, NveViewStyle.inputType(true, false, NveTables.Values.InputKind.NUMBER))
        assertEquals(InputType.TYPE_CLASS_PHONE, NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEL))
        assertEquals(number or password, NveViewStyle.inputType(true, false, NveTables.Values.InputKind.TEL))
        assertEquals(
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD,
            NveViewStyle.inputType(true, true, NveTables.Values.InputKind.EMAIL) and InputType.TYPE_TEXT_FLAG_MULTI_LINE.inv(),
        )

        val s = scene(1)
        s.set(s.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 4, NveTables.TextInput.SECURE, 1)
            .set(s.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 4, NveTables.TextInput.INPUT_KIND, NveTables.Values.InputKind.TEL)
        apply(s)
        val edit = view(s, 4) as EditText
        assertEquals(number or password, edit.inputType)
        assertTrue("digits are masked", edit.transformationMethod is android.text.method.PasswordTransformationMethod)
    }

    @Test
    fun hardwareEnterAndImeActionsSubmitExactlyOnce() {
        assertTrue(NveTextInputs.isSubmit(EditorInfo.IME_ACTION_DONE, null))
        assertFalse(NveTextInputs.isSubmit(EditorInfo.IME_NULL, null))
        assertTrue(NveTextInputs.isSubmit(EditorInfo.IME_NULL, KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER)))
        assertFalse("the ACTION_UP half is not a second submit", NveTextInputs.isSubmit(EditorInfo.IME_NULL, KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER)))
        assertFalse(NveTextInputs.isSubmit(EditorInfo.IME_NULL, KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A)))

        val s = scene(1)
        apply(s)
        val edit = view(s, 4) as EditText
        edit.onEditorAction(EditorInfo.IME_ACTION_DONE)
        val submits = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_SUBMIT) }
        assertEquals(1, submits.size)
        assertEquals(s.id(4), submits.last().node(0))
    }

    @Test
    fun appRewritesKeepTheCaretAndRendererWritesAreNotInput() {
        val s = scene(1)
        apply(s)
        val edit = view(s, 4) as EditText
        edit.setSelection(2)
        val rewritten = scene(2).also {
            it.set(it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 4, NveTables.TextInput.VALUE, "DRAFT")
            it.dirty = intArrayOf(4)
        }
        apply(rewritten)
        assertEquals("DRAFT", edit.text.toString())
        assertEquals("the caret stays where it was", 2, edit.selectionStart)
        assertTrue("renderer writes are not text changes", host.rings.none { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) })
        edit.setText("typed\uD83D")
        val typed = host.rings.last { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals("a lone surrogate is sent as U+FFFD (5 + 3 UTF-8 bytes)", 8, typed.bytesLen(0))
        assertEquals("typed\uFFFD", typed.text(0))
    }

    @Test
    fun allSixteenAutofillHintsAndUnsetApplyCorrectImportantForAutofill() {
        val expected = listOf(
            NveTables.Values.AutofillHint.NAME to View.AUTOFILL_HINT_NAME,
            NveTables.Values.AutofillHint.GIVEN_NAME to "personGivenName",
            NveTables.Values.AutofillHint.FAMILY_NAME to "personFamilyName",
            NveTables.Values.AutofillHint.EMAIL to View.AUTOFILL_HINT_EMAIL_ADDRESS,
            NveTables.Values.AutofillHint.USERNAME to View.AUTOFILL_HINT_USERNAME,
            NveTables.Values.AutofillHint.CURRENT_PASSWORD to View.AUTOFILL_HINT_PASSWORD,
            NveTables.Values.AutofillHint.NEW_PASSWORD to "newPassword",
            NveTables.Values.AutofillHint.ONE_TIME_CODE to "smsOTPCode",
            NveTables.Values.AutofillHint.TEL to View.AUTOFILL_HINT_PHONE,
            NveTables.Values.AutofillHint.STREET_ADDRESS to "streetAddress",
            NveTables.Values.AutofillHint.POSTAL_CODE to View.AUTOFILL_HINT_POSTAL_CODE,
            NveTables.Values.AutofillHint.COUNTRY to "addressCountry",
            NveTables.Values.AutofillHint.CC_NUMBER to View.AUTOFILL_HINT_CREDIT_CARD_NUMBER,
            NveTables.Values.AutofillHint.CC_EXP to View.AUTOFILL_HINT_CREDIT_CARD_EXPIRATION_DATE,
            NveTables.Values.AutofillHint.CC_CSC to View.AUTOFILL_HINT_CREDIT_CARD_SECURITY_CODE,
        )

        var frame = 1L
        // Absent autofill -> IMPORTANT_FOR_AUTOFILL_AUTO, null hints.
        val unset = scene(frame++)
        apply(unset)
        val edit = view(unset, 4) as EditText
        assertEquals(View.IMPORTANT_FOR_AUTOFILL_AUTO, edit.importantForAutofill)
        assertEquals(null, edit.autofillHints)

        // Explicit OFF -> IMPORTANT_FOR_AUTOFILL_NO, null hints.
        val off = scene(frame++).also {
            it.set(it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 4, NveTables.TextInput.AUTOFILL, NveTables.Values.AutofillHint.OFF)
            it.dirty = intArrayOf(4)
        }
        apply(off)
        assertEquals(View.IMPORTANT_FOR_AUTOFILL_NO, edit.importantForAutofill)
        assertEquals(null, edit.autofillHints)

        for ((hint, expectedStr) in expected) {
            val next = scene(frame++).also {
                it.set(it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS), 4, NveTables.TextInput.AUTOFILL, hint)
                it.dirty = intArrayOf(4)
            }
            apply(next)
            assertEquals("hint=$hint importance", View.IMPORTANT_FOR_AUTOFILL_YES, edit.importantForAutofill)
            assertEquals("hint=$hint value", listOf(expectedStr), edit.autofillHints?.toList())
        }
    }

    @Test
    fun inputModesImeOptionsAndMaxLengthApplyCorrectly() {
        assertEquals(
            InputType.TYPE_CLASS_NUMBER,
            NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.NUMERIC, -1),
        )
        assertEquals(
            InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL,
            NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.DECIMAL, -1),
        )
        assertEquals(
            InputType.TYPE_CLASS_PHONE,
            NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.TEL, -1),
        )
        assertEquals(
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
            NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.EMAIL, -1),
        )
        assertEquals(
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI,
            NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.URL, -1),
        )
        assertEquals(
            InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_VARIATION_PASSWORD,
            NveViewStyle.inputType(true, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.NUMERIC, -1),
        )
        assertEquals(
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_WORDS,
            NveViewStyle.inputType(false, false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.TEXT, NveTables.Values.AutofillHint.NAME),
        )
        assertEquals(
            EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_EXTRACT_UI,
            NveViewStyle.imeOptions(false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.SEARCH),
        )
        assertEquals(
            EditorInfo.IME_ACTION_NONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI,
            NveViewStyle.imeOptions(true, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.SEARCH),
        )
        assertEquals(
            EditorInfo.IME_ACTION_DONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI,
            NveViewStyle.imeOptions(false, NveTables.Values.InputKind.TEXT, NveTables.Values.InputMode.TEXT),
        )

        val s1 = scene(1).also {
            val inp = it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
            it.set(inp, 4, NveTables.TextInput.INPUT_MODE, NveTables.Values.InputMode.SEARCH)
            it.set(inp, 4, NveTables.TextInput.MAX_LENGTH, 6)
        }
        apply(s1)
        val edit = view(s1, 4) as EditText
        assertEquals(EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_EXTRACT_UI, edit.imeOptions)
        assertEquals(1, edit.filters.size)
        assertEquals(6, (edit.filters[0] as NveViewStyle.GraphemeLengthFilter).max)
        edit.setText("12345678")
        assertEquals("GraphemeLengthFilter clamps overlong ASCII edits", "123456", edit.text.toString())

        // ZWJ family emoji counts as 1 grapheme cluster (not 5 UTF-16 code units).
        val zwj = "\uD83D\uDC68\u200D\uD83D\uDC69\u200D\uD83D\uDC67"
        val sixGraphemes = "$zwj$zwj${zwj}abc"
        edit.setText("$sixGraphemes$zwj")
        assertEquals("GraphemeLengthFilter counts ZWJ emoji as 1 grapheme", sixGraphemes, edit.text.toString())

        // Active IME composing span is never truncated mid-composition.
        val composing = SpannableString("にほんごとてもながい")
        BaseInputConnection.setComposingSpans(composing)
        val filteredComposing = edit.filters[0].filter(composing, 0, composing.length, edit.text, 0, edit.text.length)
        assertEquals("IME composing span passes through untouched", null, filteredComposing)

        val s2 = scene(2).also { it.dirty = intArrayOf(4) }
        apply(s2)
        assertEquals("clearing maxLength removes filter", 0, edit.filters.size)
    }

    @Test
    fun gboardComposingTextClampsOnFinishComposingSubmitAndBlur() {
        val s1 = scene(1).also {
            val inp = it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
            it.set(inp, 4, NveTables.TextInput.VALUE, "")
            it.set(inp, 4, NveTables.TextInput.MAX_LENGTH, 4)
        }
        apply(s1)
        val edit = view(s1, 4) as EditText
        val ic = edit.onCreateInputConnection(EditorInfo()) ?: BaseInputConnection(edit, true)

        // 1. Gboard predictive composing word exceeds maxLength mid-preedit, then finishComposingText()
        //    removes SPAN_COMPOSING without calling InputFilter.filter() -> SpanWatcher clamps to 4
        //    graphemes, emits textChange("hell"), and Done submits "hell" without duplicate textChange.
        assertTrue(ic.setComposingText("helloworld", 1))
        assertEquals("preedit stays unclamped while composing", "helloworld", edit.text.toString())
        assertTrue(
            "no unclamped textChange emitted mid-composition",
            host.rings.none { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) },
        )

        assertTrue(ic.finishComposingText())
        assertEquals("finishComposingText clamps committed text to maxLength", "hell", edit.text.toString())
        val changesAfterFinish = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals(1, changesAfterFinish.size)
        assertEquals("hell", changesAfterFinish.last().text(0))

        edit.onEditorAction(EditorInfo.IME_ACTION_DONE)
        val submitsAfterDone = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_SUBMIT) }
        assertEquals(1, submitsAfterDone.size)
        assertEquals("hell", submitsAfterDone.last().text(0))
        assertEquals(
            "submit after finishComposingText must not duplicate textChange",
            1,
            host.rings.count { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) },
        )

        // 2. Submitting directly while Gboard still holds a composing span flushes, clamps, and submits.
        edit.setText("")
        host.rings.clear()
        assertTrue(ic.setComposingText("abcdefgh", 1))
        assertEquals("abcdefgh", edit.text.toString())
        edit.onEditorAction(EditorInfo.IME_ACTION_DONE)
        assertEquals("direct submit clamps composing text", "abcd", edit.text.toString())
        val directChanges = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        val directSubmits = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_SUBMIT) }
        assertEquals(1, directChanges.size)
        assertEquals("abcd", directChanges.last().text(0))
        assertEquals(1, directSubmits.size)
        assertEquals("abcd", directSubmits.last().text(0))

        // 3. Blurring directly while Gboard holds a composing span flushes and clamps before blur.
        edit.setText("")
        host.rings.clear()
        assertTrue(ic.setComposingText("wxyz1234", 1))
        assertEquals("wxyz1234", edit.text.toString())
        edit.onFocusChangeListener?.onFocusChange(edit, false)
        assertEquals("blur clamps composing text", "wxyz", edit.text.toString())
        val blurChanges = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals(1, blurChanges.size)
        assertEquals("wxyz", blurChanges.last().text(0))
        assertTrue(host.rings.last().isEvent(NveAbi.TABLE_INTERACTION, NveAbi.INTERACTION_EVENT_BLUR))
    }

    @Test
    fun multiKeystrokeGboardCjkCommitAndControlledComposingNeverCrashOrLeakMidPreedit() {
        // 1. Multi-keystroke Gboard sequence on maxLength = 4 past maxLength + 2:
        //    "h" -> "he" -> "hel" -> "hell" -> "hello" -> "hellow" -> finishComposingText().
        //    Must never throw IndexOutOfBoundsException during replaceText, emit 0 mid-composition
        //    textChange events, preserve "hellow" while composing, then clamp to "hell" once.
        val s1 = scene(1).also {
            val inp = it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
            it.set(inp, 4, NveTables.TextInput.VALUE, "")
            it.set(inp, 4, NveTables.TextInput.MAX_LENGTH, 4)
        }
        apply(s1)
        val edit = view(s1, 4) as EditText
        val ic = edit.onCreateInputConnection(EditorInfo())
        assertTrue("EditText supplies EditableInputConnection", ic != null)

        for (step in listOf("h", "he", "hel", "hell", "hello", "hellow")) {
            assertTrue("setComposingText($step)", ic!!.setComposingText(step, 1))
            assertEquals("composing buffer holds $step", step, edit.text.toString())
            assertTrue(
                "0 mid-composition textChange on step '$step'",
                host.rings.none { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) },
            )
        }
        assertTrue(ic!!.finishComposingText())
        assertEquals("finishComposingText clamps 'hellow' -> 'hell'", "hell", edit.text.toString())
        val gboardChanges = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals(1, gboardChanges.size)
        assertEquals("hell", gboardChanges.last().text(0))

        // 2. CJK candidate replacement from over-limit preedit on maxLength = 4:
        //    setComposingText("あいうえお", 1) -> commitText("柿", 1)
        //    Must never throw IndexOutOfBoundsException or emit bogus "あいうえ" intermediate event.
        edit.setText("")
        host.rings.clear()
        assertTrue(ic.setComposingText("あいうえお", 1))
        assertEquals("あいうえお", edit.text.toString())
        assertTrue(host.rings.none { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) })
        assertTrue(ic.commitText("柿", 1))
        assertEquals("柿", edit.text.toString())
        val cjkChanges = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals("exactly one committed CJK textChange", 1, cjkChanges.size)
        assertEquals("柿", cjkChanges.last().text(0))

        // 3. Synchronous rejecting controlled input (maxLength = 0) across consecutive
        //    setComposingText calls: zero crash and zero mid-composition textChange/revert.
        val s2 = scene(2).also {
            val inp = it.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
            it.set(inp, 4, NveTables.TextInput.VALUE, "locked")
            it.set(inp, 4, NveTables.TextInput.MAX_LENGTH, 0)
            it.dirty = intArrayOf(4)
        }
        apply(s2)
        host.synchronous = true
        host.answer = null  // app rejects edits by leaving n.value == "locked"
        host.rings.clear()
        val ic2 = edit.onCreateInputConnection(EditorInfo())
        assertTrue(ic2 != null)
        assertTrue(ic2!!.setComposingText("a", 1))
        assertTrue(ic2.setComposingText("ab", 1))
        assertTrue(ic2.setComposingText("abc", 1))
        assertTrue(
            "rejecting controlled input receives 0 mid-composition textChange",
            host.rings.none { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) },
        )
        assertTrue(ic2.finishComposingText())
        val ctrlChanges = host.rings.filter { it.isEvent(NveAbi.TABLE_TEXT_INPUT, NveAbi.TEXT_INPUT_EVENT_CHANGE) }
        assertEquals("single textChange on composition finish", 1, ctrlChanges.size)
        assertEquals("rejected controlled input snaps back safely after batch", "locked", edit.text.toString())
    }
}
