package dev.nve.modules.textinput;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import android.text.InputType;
import android.view.View;
import android.view.inputmethod.EditorInfo;

import dev.nve.modules.textinput.generated.NveTextInputTables;
import dev.nve.modules.textinput.generated.NveTextInputValues.AutofillHint;
import dev.nve.modules.textinput.generated.NveTextInputValues.InputKind;
import dev.nve.modules.textinput.generated.NveTextInputValues.InputMode;

import org.junit.jupiter.api.Test;

final class NveTextInputHintsTest {
    @Test
    void generatedTablesEventsAndValuesMatchAbi() {
        assertEquals(1, NveTextInputTables.all().length);
        assertEquals("nve.text_input", NveTextInputTables.all()[0].name);
        assertEquals(12, NveTextInputTables.TextInput.WORDS);
        assertFalse(NveTextInputTables.TextInput.DENSE);
        assertEquals(0, NveTextInputTables.TextInput.EVENTS_WORD);

        assertEquals(0, NveTextInputTables.TextInput.Event.CHANGE);
        assertEquals(1, NveTextInputTables.TextInput.Event.SUBMIT);
        assertEquals(2, NveTextInputTables.TextInput.Event.COMPOSITION_START);
        assertEquals(3, NveTextInputTables.TextInput.Event.COMPOSITION_UPDATE);
        assertEquals(4, NveTextInputTables.TextInput.Event.COMPOSITION_END);

        assertEquals(1, NveTextInputTables.TextInput.Listeners.CHANGE);
        assertEquals(2, NveTextInputTables.TextInput.Listeners.SUBMIT);
        assertEquals(4, NveTextInputTables.TextInput.Listeners.COMPOSITION_START);
        assertEquals(8, NveTextInputTables.TextInput.Listeners.COMPOSITION_UPDATE);
        assertEquals(16, NveTextInputTables.TextInput.Listeners.COMPOSITION_END);
    }

    @Test
    void autofillHintsCoverEveryGeneratedVariant() {
        assertNull(NveTextInputHints.autofillHints(AutofillHint.OFF));
        assertNull(NveTextInputHints.autofillHints(-1));
        assertNull(NveTextInputHints.autofillHints(AutofillHint.CC_CSC + 1));

        assertArrayEquals(new String[] { View.AUTOFILL_HINT_NAME }, NveTextInputHints.autofillHints(AutofillHint.NAME));
        assertArrayEquals(new String[] { "personGivenName" }, NveTextInputHints.autofillHints(AutofillHint.GIVEN_NAME));
        assertArrayEquals(new String[] { "personFamilyName" }, NveTextInputHints.autofillHints(AutofillHint.FAMILY_NAME));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_EMAIL_ADDRESS }, NveTextInputHints.autofillHints(AutofillHint.EMAIL));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_USERNAME }, NveTextInputHints.autofillHints(AutofillHint.USERNAME));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_PASSWORD }, NveTextInputHints.autofillHints(AutofillHint.CURRENT_PASSWORD));
        assertArrayEquals(new String[] { "newPassword" }, NveTextInputHints.autofillHints(AutofillHint.NEW_PASSWORD));
        assertArrayEquals(new String[] { "smsOTPCode" }, NveTextInputHints.autofillHints(AutofillHint.ONE_TIME_CODE));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_PHONE }, NveTextInputHints.autofillHints(AutofillHint.TEL));
        assertArrayEquals(new String[] { "streetAddress" }, NveTextInputHints.autofillHints(AutofillHint.STREET_ADDRESS));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_POSTAL_CODE }, NveTextInputHints.autofillHints(AutofillHint.POSTAL_CODE));
        assertArrayEquals(new String[] { "addressCountry" }, NveTextInputHints.autofillHints(AutofillHint.COUNTRY));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_CREDIT_CARD_NUMBER }, NveTextInputHints.autofillHints(AutofillHint.CC_NUMBER));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_CREDIT_CARD_EXPIRATION_DATE }, NveTextInputHints.autofillHints(AutofillHint.CC_EXP));
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_CREDIT_CARD_SECURITY_CODE }, NveTextInputHints.autofillHints(AutofillHint.CC_CSC));

        // Returned array is defensively copied so callers cannot mutate the static lookup table.
        final String[] copy = NveTextInputHints.autofillHints(AutofillHint.EMAIL);
        assertNotNull(copy);
        copy[0] = "tampered";
        assertArrayEquals(new String[] { View.AUTOFILL_HINT_EMAIL_ADDRESS }, NveTextInputHints.autofillHints(AutofillHint.EMAIL));

        // applyAutofillHints safely no-ops on null views without throwing.
        NveTextInputHints.applyAutofillHints(null, AutofillHint.EMAIL);
        NveTextInputHints.applyAutofillHints(null, AutofillHint.OFF);
        NveTextInputHints.applyAutofillHints(null, -1);
    }

    @Test
    void inputTypeAndImeOptionsResolveModesKindsAndSecurity() {
        assertEquals(InputMode.EMAIL, NveTextInputHints.effectiveInputMode(InputMode.TEXT, InputKind.EMAIL));
        assertEquals(InputMode.DECIMAL, NveTextInputHints.effectiveInputMode(InputMode.TEXT, InputKind.NUMBER));
        assertEquals(InputMode.NUMERIC, NveTextInputHints.effectiveInputMode(InputMode.NUMERIC, InputKind.EMAIL));
        assertTrue(NveTextInputHints.isSecure(false, InputKind.PASSWORD));
        assertFalse(NveTextInputHints.isSecure(false, InputKind.TEXT));

        assertEquals(
                InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_VARIATION_PASSWORD,
                NveTextInputHints.inputType(true, false, InputKind.TEXT, InputMode.NUMERIC, -1));
        assertEquals(
                InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD,
                NveTextInputHints.inputType(false, false, InputKind.PASSWORD, InputMode.TEXT, -1));
        assertEquals(
                InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_FLAG_DECIMAL,
                NveTextInputHints.inputType(false, false, InputKind.NUMBER, InputMode.TEXT, -1));
        assertEquals(
                InputType.TYPE_CLASS_PHONE,
                NveTextInputHints.inputType(false, false, InputKind.TEL, InputMode.TEXT, -1));
        assertEquals(
                InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_WORDS,
                NveTextInputHints.inputType(false, false, InputKind.TEXT, InputMode.TEXT, AutofillHint.NAME));
        assertEquals(
                InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES | InputType.TYPE_TEXT_FLAG_MULTI_LINE,
                NveTextInputHints.inputType(false, true, InputKind.TEXT, InputMode.TEXT, -1));

        assertEquals(
                EditorInfo.IME_ACTION_SEARCH | EditorInfo.IME_FLAG_NO_EXTRACT_UI,
                NveTextInputHints.imeOptions(false, InputKind.SEARCH, InputMode.TEXT));
        assertEquals(
                EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI,
                NveTextInputHints.imeOptions(true, InputKind.SEARCH, InputMode.TEXT));
        assertEquals(
                EditorInfo.IME_ACTION_DONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI,
                NveTextInputHints.imeOptions(false, InputKind.TEXT, InputMode.TEXT));

        assertEquals("123456", NveTextInputHints.clampGraphemes("12345678", 6));
        assertEquals("a\uD83D\uDC4B\uD83C\uDFFD", NveTextInputHints.clampGraphemes("a\uD83D\uDC4B\uD83C\uDFFDxyz", 2));
        assertEquals("short", NveTextInputHints.clampGraphemes("short", 0));
    }

    @Test
    void controlledTextHandlesAbaRaceFifoValueGenAndDeferredCompositionReset() {
        // A -> B -> A unrelated-frame echo race: unchanged appValue must not evict ["B", "A"].
        final NveControlledText aba = new NveControlledText();
        assertTrue(aba.appPublished("A", "", 0));
        assertTrue(aba.userEdited("B"));
        assertTrue(aba.userEdited("A"));
        assertFalse(aba.appPublished("A", "A", 0));
        assertFalse(aba.appPublished("B", "A", 0));
        assertFalse(aba.appPublished("A", "A", 0));
        assertTrue(aba.appPublished("C", "A", 0));
        assertEquals("C", aba.appValue());

        // 32-entry FIFO cap: e0 evicted while e1..e32 remain in flight.
        final NveControlledText fifo = new NveControlledText();
        assertTrue(fifo.appPublished("", "", 0));
        for (int i = 0; i <= NveControlledText.MAX_IN_FLIGHT; i++) {
            assertTrue(fifo.userEdited("e" + i));
        }
        assertFalse(fifo.appPublished("e1", "e32", 0));
        assertFalse(fifo.appPublished("e32", "e32", 0));
        assertTrue(fifo.appPublished("reset", "e32", 0));

        // Deferred ValueGeneration reset across active composition replays on cancel.
        final NveControlledText comp = new NveControlledText();
        assertTrue(comp.appPublished("base", "", 1));
        assertTrue(comp.userEdited("local"));
        comp.deferAppValue("base", 2);
        assertTrue(comp.hasPendingPublish());
        assertEquals(1, comp.lastValueGen());
        assertTrue(comp.replayPendingPublish("local"));
        assertEquals("base", comp.appValue());
        assertEquals(2, comp.lastValueGen());
        assertFalse(comp.hasPendingPublish());

        // Synchronous verdict advances valueGen and absorbs matching edits.
        assertTrue(comp.userEdited("typed"));
        assertTrue(comp.appAnswered("TYPED", 5));
        assertEquals("TYPED", comp.appValue());
        assertEquals(5, comp.lastValueGen());
        assertFalse(comp.appPublished("TYPED", "TYPED", 5));
    }
}
