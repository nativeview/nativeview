package dev.nve.modules.textinput;

import android.text.InputType;
import android.view.View;
import android.view.inputmethod.EditorInfo;

import dev.nve.modules.textinput.generated.NveTextInputValues.AutofillHint;
import dev.nve.modules.textinput.generated.NveTextInputValues.InputKind;
import dev.nve.modules.textinput.generated.NveTextInputValues.InputMode;

/**
 * Single-source Android text-input autofill hint, {@link InputType}, and {@link EditorInfo} IME
 * options mapper consuming generated {@link dev.nve.modules.textinput.generated.NveTextInputValues}
 * constants (zero hand-copied discriminants, zero AndroidX dependency).
 */
public final class NveTextInputHints {
    private NveTextInputHints() {}

    /**
     * Static O(1) lookup table populated by generated {@link AutofillHint} discriminants (zero
     * per-frame allocations).
     */
    private static final String[][] AUTOFILL_HINTS = buildAutofillTable();

    private static String[][] buildAutofillTable() {
        final String[][] table = new String[AutofillHint.CC_CSC + 1][];
        table[AutofillHint.OFF] = null;
        table[AutofillHint.NAME] = new String[] { View.AUTOFILL_HINT_NAME };
        table[AutofillHint.GIVEN_NAME] = new String[] { "personGivenName" };
        table[AutofillHint.FAMILY_NAME] = new String[] { "personFamilyName" };
        table[AutofillHint.EMAIL] = new String[] { View.AUTOFILL_HINT_EMAIL_ADDRESS };
        table[AutofillHint.USERNAME] = new String[] { View.AUTOFILL_HINT_USERNAME };
        table[AutofillHint.CURRENT_PASSWORD] = new String[] { View.AUTOFILL_HINT_PASSWORD };
        table[AutofillHint.NEW_PASSWORD] = new String[] { "newPassword" };
        table[AutofillHint.ONE_TIME_CODE] = new String[] { "smsOTPCode" };
        table[AutofillHint.TEL] = new String[] { View.AUTOFILL_HINT_PHONE };
        table[AutofillHint.STREET_ADDRESS] = new String[] { "streetAddress" };
        table[AutofillHint.POSTAL_CODE] = new String[] { View.AUTOFILL_HINT_POSTAL_CODE };
        table[AutofillHint.COUNTRY] = new String[] { "addressCountry" };
        table[AutofillHint.CC_NUMBER] = new String[] { View.AUTOFILL_HINT_CREDIT_CARD_NUMBER };
        table[AutofillHint.CC_EXP] = new String[] { View.AUTOFILL_HINT_CREDIT_CARD_EXPIRATION_DATE };
        table[AutofillHint.CC_CSC] = new String[] { View.AUTOFILL_HINT_CREDIT_CARD_SECURITY_CODE };
        return table;
    }

    /**
     * Returns the Android autofill hint array for {@code autofill} ({@link AutofillHint}), or
     * {@code null} for {@link AutofillHint#OFF} / unknown values.
     */
    public static String[] autofillHints(int autofill) {
        if (autofill < 0 || autofill >= AUTOFILL_HINTS.length) {
            return null;
        }
        final String[] entry = AUTOFILL_HINTS[autofill];
        return entry == null ? null : entry.clone();
    }

    /**
     * Resolves effective {@link InputMode} ({@code mode} wins when non-{@link InputMode#TEXT},
     * else falls back to {@code kind}).
     */
    public static int effectiveInputMode(int mode, int kind) {
        if (mode != InputMode.TEXT) {
            return mode;
        }
        switch (kind) {
            case InputKind.EMAIL: return InputMode.EMAIL;
            case InputKind.TEL: return InputMode.TEL;
            case InputKind.URL: return InputMode.URL;
            case InputKind.NUMBER: return InputMode.DECIMAL;
            case InputKind.SEARCH: return InputMode.SEARCH;
            default: return InputMode.TEXT;
        }
    }

    /** Returns {@code true} when input masking is active ({@code secure} or {@link InputKind#PASSWORD}). */
    public static boolean isSecure(boolean secure, int kind) {
        return secure || kind == InputKind.PASSWORD;
    }

    /**
     * Android {@link InputType} bitmask for a {@code nve.text_input} row: {@code mode} (preferred)
     * with {@code kind} fallback, {@code secure}, {@code multiline}, and {@code autofill}
     * capitalization.
     */
    public static int inputType(boolean secure, boolean multiline, int kind, int mode, int autofill) {
        final int effMode = effectiveInputMode(mode, kind);
        final boolean masked = isSecure(secure, kind);
        int type;
        if (masked) {
            if (effMode == InputMode.NUMERIC
                    || effMode == InputMode.DECIMAL
                    || effMode == InputMode.TEL) {
                type = InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_VARIATION_PASSWORD;
                if (effMode == InputMode.DECIMAL) {
                    type |= InputType.TYPE_NUMBER_FLAG_DECIMAL;
                }
            } else {
                type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD;
                if (multiline) {
                    type |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
                }
            }
            return type;
        }
        switch (effMode) {
            case InputMode.NUMERIC:
                return InputType.TYPE_CLASS_NUMBER;
            case InputMode.DECIMAL:
                return InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_FLAG_DECIMAL;
            case InputMode.TEL:
                return InputType.TYPE_CLASS_PHONE;
            case InputMode.EMAIL:
                type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS;
                if (multiline) type |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
                return type;
            case InputMode.URL:
                type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI;
                if (multiline) type |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
                return type;
            default:
                type = InputType.TYPE_CLASS_TEXT;
                switch (autofill) {
                    case AutofillHint.NAME:
                    case AutofillHint.GIVEN_NAME:
                    case AutofillHint.FAMILY_NAME:
                    case AutofillHint.STREET_ADDRESS:
                    case AutofillHint.COUNTRY:
                        type |= InputType.TYPE_TEXT_FLAG_CAP_WORDS;
                        break;
                    case AutofillHint.EMAIL:
                    case AutofillHint.USERNAME:
                    case AutofillHint.CURRENT_PASSWORD:
                    case AutofillHint.NEW_PASSWORD:
                    case AutofillHint.ONE_TIME_CODE:
                    case AutofillHint.TEL:
                    case AutofillHint.POSTAL_CODE:
                    case AutofillHint.CC_NUMBER:
                    case AutofillHint.CC_EXP:
                    case AutofillHint.CC_CSC:
                        break;
                    default:
                        type |= InputType.TYPE_TEXT_FLAG_CAP_SENTENCES;
                        break;
                }
                if (multiline) type |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
                return type;
        }
    }

    /** Android {@link EditorInfo} IME options for {@code multiline}, {@code kind}, and {@code mode}. */
    public static int imeOptions(boolean multiline, int kind, int mode) {
        final int effMode = effectiveInputMode(mode, kind);
        final int action = multiline
                ? EditorInfo.IME_ACTION_NONE
                : (effMode == InputMode.SEARCH || kind == InputKind.SEARCH)
                        ? EditorInfo.IME_ACTION_SEARCH
                        : EditorInfo.IME_ACTION_DONE;
        return action | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
    }
}
