package io.github.nativeview.modules.textinput;

import android.os.Build;
import android.text.InputType;
import android.view.View;
import android.view.inputmethod.EditorInfo;

import io.github.nativeview.modules.textinput.generated.NvTextInputValues.AutofillHint;
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputKind;
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputMode;

import java.text.BreakIterator;

/**
 * Single-source Android text-input autofill hint, {@link InputType}, and {@link EditorInfo} IME
 * options mapper consuming generated {@link io.github.nativeview.modules.textinput.generated.NvTextInputValues}
 * constants (zero hand-copied discriminants, zero AndroidX dependency).
 */
public final class NvTextInputHints {
    private NvTextInputHints() {}

    private static final String[] HINT_NAME = { View.AUTOFILL_HINT_NAME };
    private static final String[] HINT_GIVEN_NAME = { "personGivenName" };
    private static final String[] HINT_FAMILY_NAME = { "personFamilyName" };
    private static final String[] HINT_EMAIL = { View.AUTOFILL_HINT_EMAIL_ADDRESS };
    private static final String[] HINT_USERNAME = { View.AUTOFILL_HINT_USERNAME };
    private static final String[] HINT_CURRENT_PASSWORD = { View.AUTOFILL_HINT_PASSWORD };
    private static final String[] HINT_NEW_PASSWORD = { "newPassword" };
    private static final String[] HINT_ONE_TIME_CODE = { "smsOTPCode" };
    private static final String[] HINT_TEL = { View.AUTOFILL_HINT_PHONE };
    private static final String[] HINT_STREET_ADDRESS = { "streetAddress" };
    private static final String[] HINT_POSTAL_CODE = { View.AUTOFILL_HINT_POSTAL_CODE };
    private static final String[] HINT_COUNTRY = { "addressCountry" };
    private static final String[] HINT_CC_NUMBER = { View.AUTOFILL_HINT_CREDIT_CARD_NUMBER };
    private static final String[] HINT_CC_EXP = { View.AUTOFILL_HINT_CREDIT_CARD_EXPIRATION_DATE };
    private static final String[] HINT_CC_CSC = { View.AUTOFILL_HINT_CREDIT_CARD_SECURITY_CODE };

    private static String[] cachedAutofillHints(int autofill) {
        switch (autofill) {
            case AutofillHint.NAME: return HINT_NAME;
            case AutofillHint.GIVEN_NAME: return HINT_GIVEN_NAME;
            case AutofillHint.FAMILY_NAME: return HINT_FAMILY_NAME;
            case AutofillHint.EMAIL: return HINT_EMAIL;
            case AutofillHint.USERNAME: return HINT_USERNAME;
            case AutofillHint.CURRENT_PASSWORD: return HINT_CURRENT_PASSWORD;
            case AutofillHint.NEW_PASSWORD: return HINT_NEW_PASSWORD;
            case AutofillHint.ONE_TIME_CODE: return HINT_ONE_TIME_CODE;
            case AutofillHint.TEL: return HINT_TEL;
            case AutofillHint.STREET_ADDRESS: return HINT_STREET_ADDRESS;
            case AutofillHint.POSTAL_CODE: return HINT_POSTAL_CODE;
            case AutofillHint.COUNTRY: return HINT_COUNTRY;
            case AutofillHint.CC_NUMBER: return HINT_CC_NUMBER;
            case AutofillHint.CC_EXP: return HINT_CC_EXP;
            case AutofillHint.CC_CSC: return HINT_CC_CSC;
            case AutofillHint.OFF:
            default:
                return null;
        }
    }

    /**
     * Returns a defensive copy of the Android autofill hint array for {@code autofill}
     * ({@link AutofillHint}), or {@code null} for {@link AutofillHint#OFF} / unknown values.
     *
     * <p>Allocates a 1-element defensive clone so callers cannot mutate the cached static arrays;
     * prefer {@link #applyAutofillHints(View, int)} on hot view-bind paths for zero allocations.
     */
    public static String[] autofillHints(int autofill) {
        final String[] entry = cachedAutofillHints(autofill);
        return entry == null ? null : entry.clone();
    }

    /**
     * Applies Android autofill hints and importance directly to {@code view} (API 26+) using the
     * cached static hint arrays with zero per-call allocations.
     */
    public static void applyAutofillHints(View view, int autofill) {
        if (view == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
            return;
        }
        if (autofill == AutofillHint.OFF) {
            view.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
            view.setAutofillHints((String[]) null);
            return;
        }
        final String[] entry = cachedAutofillHints(autofill);
        if (entry != null) {
            view.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_YES);
            view.setAutofillHints(entry);
        } else {
            view.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_AUTO);
            view.setAutofillHints((String[]) null);
        }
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

    /** Returns {@code true} when {@code inputType} disables IME suggestions / autocomplete. */
    public static boolean isSuggestionsDisabled(int inputType) {
        return (inputType & InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS) != 0;
    }

    /**
     * Android {@link InputType} bitmask for a {@code nv.text_input} row: {@code mode} (preferred)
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
                if (autofill == AutofillHint.OFF) type |= InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
                if (multiline) type |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
                return type;
            case InputMode.URL:
                type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI;
                if (autofill == AutofillHint.OFF) type |= InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
                if (multiline) type |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
                return type;
            default:
                type = InputType.TYPE_CLASS_TEXT;
                switch (autofill) {
                    case AutofillHint.OFF:
                        type |= InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
                        break;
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
        return imeOptions(multiline, kind, mode, false);
    }

    /**
     * Android {@link EditorInfo} IME options with {@link EditorInfo#IME_FLAG_NO_PERSONALIZED_LEARNING}
     * enabled on API 26+ for secure / password inputs.
     */
    public static int imeOptions(boolean multiline, int kind, int mode, boolean secure) {
        final int effMode = effectiveInputMode(mode, kind);
        final int action = multiline
                ? EditorInfo.IME_ACTION_NONE
                : (effMode == InputMode.SEARCH || kind == InputKind.SEARCH)
                        ? EditorInfo.IME_ACTION_SEARCH
                        : EditorInfo.IME_ACTION_DONE;
        int opts = action | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
        if (isSecure(secure, kind) && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            opts |= EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
        }
        return opts;
    }

    /**
     * Clamps {@code text} to at most {@code maxGraphemes} Unicode grapheme clusters
     * ({@code maxGraphemes <= 0} means unlimited), never splitting surrogate pairs or ZWJ emoji
     * sequences. Shared across Android Views and Jetpack Compose.
     */
    public static String clampGraphemes(CharSequence text, int maxGraphemes) {
        if (text == null) return "";
        final String s = text.toString();
        if (maxGraphemes <= 0 || s.length() <= maxGraphemes) return s;
        final int end = advanceGraphemes(s, 0, s.length(), maxGraphemes);
        return end >= s.length() ? s : s.substring(0, end);
    }

    static int countGraphemes(CharSequence cs, int start, int end) {
        if (end <= start) return 0;
        final BreakIterator it = BreakIterator.getCharacterInstance();
        it.setText(cs.subSequence(start, end).toString());
        int count = 0;
        while (it.next() != BreakIterator.DONE) count++;
        return count;
    }

    static int advanceGraphemes(CharSequence cs, int start, int end, int limit) {
        if (limit <= 0 || end <= start) return start;
        final BreakIterator it = BreakIterator.getCharacterInstance();
        it.setText(cs.subSequence(start, end).toString());
        int count = 0;
        int pos = 0;
        int next;
        while (count < limit && (next = it.next()) != BreakIterator.DONE) {
            pos = next;
            count++;
        }
        return start + pos;
    }
}
