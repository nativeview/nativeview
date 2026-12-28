package io.github.nativeview.modules.textinput;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import android.text.InputType;
import android.view.View;
import android.view.inputmethod.EditorInfo;

import io.github.nativeview.modules.textinput.generated.NvTextInputTables;
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.AutofillHint;
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputKind;
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputMode;

import org.junit.jupiter.api.Test;

final class NvTextInputHintsTest {
    @Test
    void generatedTablesEventsAndValuesMatchAbi() {
        assertEquals(2, NvTextInputTables.all().length);
        assertEquals("nv.text_input", NvTextInputTables.all()[0].name);
        assertEquals("nv.text_region", NvTextInputTables.all()[1].name);
        assertEquals(24, NvTextInputTables.TextInput.WORDS);
        assertFalse(NvTextInputTables.TextInput.DENSE);
        assertEquals(0, NvTextInputTables.TextInput.EVENTS_WORD);

        assertEquals(0, NvTextInputTables.TextInput.Event.CHANGE);
        assertEquals(1, NvTextInputTables.TextInput.Event.SUBMIT);
        assertEquals(2, NvTextInputTables.TextInput.Event.COMPOSITION_START);
        assertEquals(3, NvTextInputTables.TextInput.Event.COMPOSITION_UPDATE);
        assertEquals(4, NvTextInputTables.TextInput.Event.COMPOSITION_END);
        assertEquals(5, NvTextInputTables.TextInput.Event.SELECTION_CHANGE);
        assertEquals(6, NvTextInputTables.TextInput.Event.SELECTION_RECT);

        assertEquals(1, NvTextInputTables.TextInput.Listeners.CHANGE);
        assertEquals(2, NvTextInputTables.TextInput.Listeners.SUBMIT);
        assertEquals(4, NvTextInputTables.TextInput.Listeners.COMPOSITION_START);
        assertEquals(8, NvTextInputTables.TextInput.Listeners.COMPOSITION_UPDATE);
        assertEquals(16, NvTextInputTables.TextInput.Listeners.COMPOSITION_END);
        assertEquals(32, NvTextInputTables.TextInput.Listeners.SELECTION_CHANGE);
        assertEquals(64, NvTextInputTables.TextInput.Listeners.SELECTION_RECT);
    }

    @Test
    void autofillHintsCoverEveryGeneratedVariant() {
        assertNull(NvTextInputHints.autofillHints(AutofillHint.OFF));
        assertNull(NvTextInputHints.autofillHints(-1));
        assertNull(NvTextInputHints.autofillHints(AutofillHint.CC_CSC + 1));

        assertArrayEquals(new String[] { View.AUTOFILL_HINT_NAME }, NvTextInputHints.autofillHints(AutofillHint.NAME));
        assertArrayEquals(new String[] { "personGivenName" }, NvTextInputHints.autofillHints(AutofillHint.GIVEN_NAME));
        assertArrayEquals(new String[] { "personFamilyName" }, NvTextInputHints.autofillHints(AutofillHint.FAMILY_NAME));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_EMAIL_ADDRESS }, NvTextInputHints.autofillHints(AutofillHint.EMAIL));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_USERNAME }, NvTextInputHints.autofillHints(AutofillHint.USERNAME));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_PASSWORD }, NvTextInputHints.autofillHints(AutofillHint.CURRENT_PASSWORD));
        assertArrayEquals(new String[] { "newPassword" }, NvTextInputHints.autofillHints(AutofillHint.NEW_PASSWORD));
        assertArrayEquals(new String[] { "smsOTPCode" }, NvTextInputHints.autofillHints(AutofillHint.ONE_TIME_CODE));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_PHONE }, NvTextInputHints.autofillHints(AutofillHint.TEL));
        assertArrayEquals(new String[] { "streetAddress" }, NvTextInputHints.autofillHints(AutofillHint.STREET_ADDRESS));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_POSTAL_CODE }, NvTextInputHints.autofillHints(AutofillHint.POSTAL_CODE));
        assertArrayEquals(new String[] { "addressCountry" }, NvTextInputHints.autofillHints(AutofillHint.COUNTRY));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_CREDIT_CARD_NUMBER }, NvTextInputHints.autofillHints(AutofillHint.CC_NUMBER));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_CREDIT_CARD_EXPIRATION_DATE }, NvTextInputHints.autofillHints(AutofillHint.CC_EXP));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_CREDIT_CARD_SECURITY_CODE }, NvTextInputHints.autofillHints(AutofillHint.CC_CSC));

        // Returned array is defensively copied so callers cannot mutate the static lookup table.
        final String[] copy = NvTextInputHints.autofillHints(AutofillHint.EMAIL);
        assertNotNull(copy);
        copy[0] = "tampered";
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_EMAIL_ADDRESS }, NvTextInputHints.autofillHints(AutofillHint.EMAIL));

        // applyAutofillHints safely no-ops on null views without throwing.
        NvTextInputHints.applyAutofillHints(null, AutofillHint.EMAIL);
        NvTextInputHints.applyAutofillHints(null, AutofillHint.OFF);
        NvTextInputHints.applyAutofillHints(null, -1);
    }

    @Test
    void inputTypeAndImeOptionsResolveModesKindsAndSecurity() {
        assertEquals(InputMode.EMAIL, NvTextInputHints.effectiveInputMode(InputMode.TEXT, InputKind.EMAIL));
        assertEquals(InputMode.DECIMAL, NvTextInputHints.effectiveInputMode(InputMode.TEXT, InputKind.NUMBER));
        assertEquals(InputMode.NUMERIC, NvTextInputHints.effectiveInputMode(InputMode.NUMERIC, InputKind.EMAIL));
        assertTrue(NvTextInputHints.isSecure(false, InputKind.PASSWORD));
        assertFalse(NvTextInputHints.isSecure(false, InputKind.TEXT));

        assertEquals(
                InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_VARIATION_PASSWORD,
                NvTextInputHints.inputType(true, false, InputKind.TEXT, InputMode.NUMERIC, -1));
        assertEquals(
                InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD,
                NvTextInputHints.inputType(false, false, InputKind.PASSWORD, InputMode.TEXT, -1));
        assertFalse(NvTextInputHints.effectiveMultiline(true, true, InputKind.PASSWORD));
        assertFalse(NvTextInputHints.effectiveMultiline(true, false, InputKind.PASSWORD));
        assertTrue(NvTextInputHints.effectiveMultiline(true, false, InputKind.TEXT));
        assertEquals(
                InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD,
                NvTextInputHints.inputType(true, true, InputKind.PASSWORD, InputMode.TEXT, -1));
        assertEquals(
                EditorInfo.IME_ACTION_DONE
                        | EditorInfo.IME_FLAG_NO_EXTRACT_UI
                        | (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O
                                ? EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
                                : 0),
                NvTextInputHints.imeOptions(true, InputKind.PASSWORD, InputMode.TEXT, true));
        assertEquals(
                InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_FLAG_DECIMAL,
                NvTextInputHints.inputType(false, false, InputKind.NUMBER, InputMode.TEXT, -1));
        assertEquals(
                InputType.TYPE_CLASS_PHONE,
                NvTextInputHints.inputType(false, false, InputKind.TEL, InputMode.TEXT, -1));
        assertEquals(
                InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_WORDS,
                NvTextInputHints.inputType(false, false, InputKind.TEXT, InputMode.TEXT, AutofillHint.NAME));
        assertEquals(
                InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES | InputType.TYPE_TEXT_FLAG_MULTI_LINE,
                NvTextInputHints.inputType(false, true, InputKind.TEXT, InputMode.TEXT, -1));

        assertEquals(
                EditorInfo.IME_ACTION_SEARCH | EditorInfo.IME_FLAG_NO_EXTRACT_UI,
                NvTextInputHints.imeOptions(false, InputKind.SEARCH, InputMode.TEXT));
        assertEquals(
                EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI,
                NvTextInputHints.imeOptions(true, InputKind.SEARCH, InputMode.TEXT));
        assertEquals(
                EditorInfo.IME_ACTION_DONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI,
                NvTextInputHints.imeOptions(false, InputKind.TEXT, InputMode.TEXT));

        assertEquals("123456", NvTextInputHints.clampGraphemes("12345678", 6));
        assertEquals("a\uD83D\uDC4B\uD83C\uDFFD", NvTextInputHints.clampGraphemes("a\uD83D\uDC4B\uD83C\uDFFDxyz", 2));
        assertEquals("short", NvTextInputHints.clampGraphemes("short", 0));
    }

    @Test
    void controlledTextHandlesAbaRaceFifoValueGenAndDeferredCompositionReset() {
        // A -> B -> A unrelated-frame echo race: unchanged appValue must not evict ["B", "A"].
        final NvControlledText aba = new NvControlledText();
        assertTrue(aba.appPublished("A", "", 0));
        assertTrue(aba.userEdited("B"));
        assertTrue(aba.userEdited("A"));
        assertFalse(aba.appPublished("A", "A", 0));
        assertFalse(aba.appPublished("B", "A", 0));
        assertFalse(aba.appPublished("A", "A", 0));
        assertTrue(aba.appPublished("C", "A", 0));
        assertEquals("C", aba.appValue());

        // Same-generation delayed echo (A@0 -> user B -> user C -> app B@0) preserves newer typing C.
        final NvControlledText sameGen = new NvControlledText();
        assertTrue(sameGen.appPublished("A", "", 0));
        assertTrue(sameGen.userEdited("B"));
        assertTrue(sameGen.userEdited("C"));
        assertFalse(sameGen.appPublished("B", "C", 0));
        assertEquals("B", sameGen.appValue());
        assertEquals("C", sameGen.dispatched());
        assertFalse(sameGen.appPublished("C", "C", 0));

        // Explicit generation-bumped reset to intermediate edit (A@0 -> user B -> user C -> app B@1)
        // unconditionally resets to B and clears the echo queue.
        final NvControlledText reset = new NvControlledText();
        assertTrue(reset.appPublished("A", "", 0));
        assertTrue(reset.userEdited("B"));
        assertTrue(reset.userEdited("C"));
        assertTrue(reset.appPublished("B", "C", 1));
        assertEquals("B", reset.appValue());
        assertEquals("B", reset.dispatched());
        assertEquals(1, reset.lastValueGen());
        assertTrue(reset.appPublished("C", "B", 1));

        // ABA & repeated resets (A@0 -> user B -> app B@1 -> user C -> app B@2).
        final NvControlledText rep = new NvControlledText();
        assertTrue(rep.appPublished("A", "", 0));
        assertTrue(rep.userEdited("B"));
        assertFalse(rep.appPublished("B", "B", 1));
        assertEquals(1, rep.lastValueGen());
        assertTrue(rep.userEdited("C"));
        assertTrue(rep.appPublished("B", "C", 2));
        assertEquals("B", rep.appValue());
        assertEquals(2, rep.lastValueGen());

        // 32-entry FIFO cap: e0 evicted while e1..e32 remain in flight at same gen;
        // bumped valueGen resets even to in-flight e1.
        final NvControlledText fifo = new NvControlledText();
        assertTrue(fifo.appPublished("", "", 0));
        for (int i = 0; i <= NvControlledText.MAX_IN_FLIGHT; i++) {
            assertTrue(fifo.userEdited("e" + i));
        }
        assertFalse(fifo.appPublished("e1", "e32", 0));
        assertFalse(fifo.appPublished("e32", "e32", 0));
        assertTrue(fifo.appPublished("reset", "e32", 0));

        final NvControlledText fifoGen = new NvControlledText();
        assertTrue(fifoGen.appPublished("", "", 0));
        for (int i = 0; i <= NvControlledText.MAX_IN_FLIGHT; i++) {
            assertTrue(fifoGen.userEdited("e" + i));
        }
        assertTrue(fifoGen.appPublished("e1", "e32", 1));
        assertEquals("e1", fifoGen.appValue());
        assertEquals(1, fifoGen.lastValueGen());

        // Deferred ValueGeneration reset to intermediate edit across active composition replays on cancel.
        final NvControlledText comp = new NvControlledText();
        assertTrue(comp.appPublished("A", "", 1));
        assertTrue(comp.userEdited("B"));
        assertTrue(comp.userEdited("C"));
        comp.deferAppValue("B", 2);
        assertTrue(comp.hasPendingPublish());
        assertEquals(1, comp.lastValueGen());
        assertTrue(comp.replayPendingPublish("C"));
        assertEquals("B", comp.appValue());
        assertEquals(2, comp.lastValueGen());
        assertFalse(comp.hasPendingPublish());

        // Synchronous verdict advances valueGen and absorbs matching edits.
        assertTrue(comp.userEdited("typed"));
        assertTrue(comp.appAnswered("TYPED", 5));
        assertEquals("TYPED", comp.appValue());
        assertEquals(5, comp.lastValueGen());
        assertFalse(comp.appPublished("TYPED", "TYPED", 5));

        // Reverting selectionGen back to lastSelectionGen during IME clears stale deferred selection.
        final NvTextInputSelection sel = new NvTextInputSelection();
        assertTrue(sel.appPublished("hello", 0, 2, 1, null));
        sel.deferAppSelection(2, 5, 2);
        assertTrue(sel.hasPendingSelection());
        sel.deferAppSelection(0, 2, 1);
        assertFalse(sel.hasPendingSelection());
    }
}
