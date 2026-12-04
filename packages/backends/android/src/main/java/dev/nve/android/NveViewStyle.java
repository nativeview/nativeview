package dev.nve.android;

import android.app.Activity;
import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.text.Editable;
import android.text.InputFilter;
import android.text.InputType;
import android.text.Spannable;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.TextPaint;
import android.text.style.BackgroundColorSpan;
import android.text.style.ForegroundColorSpan;
import android.text.style.MetricAffectingSpan;
import android.text.style.StrikethroughSpan;
import android.text.style.UnderlineSpan;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.autofill.AutofillManager;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.EditText;
import android.widget.ImageView;
import android.widget.RadioButton;
import android.widget.Switch;
import android.widget.TextView;

import dev.nve.host.ParagraphSlabs;
import dev.nve.host.Rgba;
import dev.nve.host.SceneReader;
import dev.nve.host.SceneSemantics;
import dev.nve.host.SceneSemantics.Tables;
import dev.nve.host.SceneSemantics.TextStyle;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveRuntimeAbi;
import dev.nve.host.generated.NveTables;

import java.lang.reflect.Method;
import java.text.BreakIterator;

/**
 * Applies the published standard tables of one node to its Android {@link View}. Per-view
 * styling objects (background drawable, accessibility delegate) live in {@link ViewState} and are
 * reused across frames, so restyling a node allocates nothing in steady state.
 */
final class NveViewStyle {
    private NveViewStyle() {}

    private static final InputFilter[] NO_FILTERS = new InputFilter[0];

    /**
     * Static O(1) lookup table indexed by {@code NveTables.Values.AutofillHint.*} (zero per-frame
     * allocations). Uses standard Android Framework / W3C hint strings without requiring AndroidX.
     */
    private static final String[][] AUTOFILL_HINTS = {
        null,                                               // OFF (0)
        new String[] { View.AUTOFILL_HINT_NAME },           // NAME (1)
        new String[] { "personGivenName" },                 // GIVEN_NAME (2)
        new String[] { "personFamilyName" },                // FAMILY_NAME (3)
        new String[] { View.AUTOFILL_HINT_EMAIL_ADDRESS },  // EMAIL (4)
        new String[] { View.AUTOFILL_HINT_USERNAME },       // USERNAME (5)
        new String[] { View.AUTOFILL_HINT_PASSWORD },       // CURRENT_PASSWORD (6)
        new String[] { "newPassword" },                     // NEW_PASSWORD (7)
        new String[] { "smsOTPCode" },                      // ONE_TIME_CODE (8)
        new String[] { View.AUTOFILL_HINT_PHONE },          // TEL (9)
        new String[] { "streetAddress" },                   // STREET_ADDRESS (10)
        new String[] { View.AUTOFILL_HINT_POSTAL_CODE },    // POSTAL_CODE (11)
        new String[] { "addressCountry" },                  // COUNTRY (12)
        new String[] { View.AUTOFILL_HINT_CREDIT_CARD_NUMBER },          // CC_NUMBER (13)
        new String[] { View.AUTOFILL_HINT_CREDIT_CARD_EXPIRATION_DATE }, // CC_EXP (14)
        new String[] { View.AUTOFILL_HINT_CREDIT_CARD_SECURITY_CODE },   // CC_CSC (15)
    };

    /** Reusable per-view styling state. */
    static final class ViewState {
        GradientDrawable background;
        final A11y a11y = new A11y();
        /** Input traits last applied to an {@link EditText} (cached for 0 steady-state allocations). */
        int inputType = -1;
        int imeOptions = -1;
        int autofillHint = Integer.MIN_VALUE;
        int maxLength = -1;
        boolean readOnly;
        /** Non-editable text selectability last applied to a {@link TextView}. */
        boolean textSelectable;
        /** True when {@link #applyAccessibility} last applied a non-empty {@code Accessibility.LABEL}. */
        boolean hasA11yLabel;
    }

    /** Background, border, radius, opacity, z order, and visibility from `nve.visual` / `nve.overlay`. */
    static void applyBox(View view, ViewState st, Tables t, SceneReader s, int index, float density) {
        applyBox(view, st, t, s, index, density, false);
    }

    /**
     * Background, border, radius, opacity, z order, and visibility from `nve.visual` / `nve.overlay`.
     * When {@code preserveDefaultBackground} is {@code true} (native view components), never clears
     * a view's platform-default background unless NVE previously attached {@link ViewState#background}.
     */
    static void applyBox(
            View view, ViewState st, Tables t, SceneReader s, int index, float density,
            boolean preserveDefaultBackground) {
        final boolean displayNone = SceneSemantics.displayNone(s, index);
        final int row = s.rowOf(t.visual, index);
        final boolean paintView = view instanceof NveAndroidPaintView;
        if (row < 0) {
            if (!preserveDefaultBackground || (st.background != null && view.getBackground() == st.background)) {
                view.setBackground(null);
            }
            view.setClipToOutline(false);
            if (paintView) ((NveAndroidPaintView) view).setBoxBorder(0, 0f, 0f);
            view.setAlpha(1f);
            view.setTranslationZ(0f);
            view.setVisibility(displayNone ? View.GONE : View.VISIBLE);
            return;
        }
        final TableReader v = t.visual;
        final int bg = v.color(row, NveTables.Visual.BACKGROUND);
        final int border = v.color(row, NveTables.Visual.BORDER_COLOR);
        final float borderWidth = Math.max(0f, SceneSemantics.finite(v.f32(row, NveTables.Visual.BORDER_WIDTH), 0f));
        final float radius = Math.max(0f, SceneSemantics.finite(v.f32(row, NveTables.Visual.BORDER_RADIUS), 0f));
        final boolean stroke = Rgba.a(border) != 0 && borderWidth > 0f;
        if (Rgba.a(bg) != 0 || stroke || radius > 0f) {
            if (st.background == null) st.background = new GradientDrawable();
            final GradientDrawable d = st.background;
            d.setColor(Rgba.toArgb(bg));
            d.setCornerRadius(radius * density);
            if (paintView) {
                d.setStroke(0, 0);
                ((NveAndroidPaintView) view).setBoxBorder(stroke ? Rgba.toArgb(border) : 0, stroke ? Math.max(1f, borderWidth * density) : 0f, radius * density);
            } else {
                d.setStroke(stroke ? Math.max(1, Math.round(borderWidth * density)) : 0, Rgba.toArgb(border));
            }
            if (view.getBackground() != d) view.setBackground(d);
            view.setClipToOutline(radius > 0f);
        } else {
            if (!preserveDefaultBackground || (st.background != null && view.getBackground() == st.background)) {
                view.setBackground(null);
            }
            view.setClipToOutline(false);
            if (paintView) ((NveAndroidPaintView) view).setBoxBorder(0, 0f, 0f);
        }
        view.setAlpha(Math.max(0f, Math.min(1f, SceneSemantics.finite(v.f32(row, NveTables.Visual.OPACITY), 1f))));
        view.setTranslationZ(v.i32(row, NveTables.Visual.Z_INDEX) * density);
        // GONE for display:none / closed Overlay; INVISIBLE keeps space for visibility:hidden.
        view.setVisibility(displayNone
                ? View.GONE
                : (v.u32(row, NveTables.Visual.VISIBILITY) == NveTables.Values.Visibility.HIDDEN
                        ? View.INVISIBLE
                        : View.VISIBLE));
    }

    static void applyText(TextView tv, TextStyle st) {
        tv.setTextColor(Rgba.toArgb(st.color));
        tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, st.fontSize);  // sanitized by SceneSemantics
        tv.setTypeface(NveTextMeasurer.typeface(st.fontWeight, st.italic));
        applyParagraphLayout(tv, st.align, NveRuntimeAbi.BASE_DIR_AUTO);
    }

    static void applyParagraphLayout(TextView tv, int align, int baseDirection) {
        if (baseDirection == NveRuntimeAbi.BASE_DIR_RTL) {
            tv.setTextDirection(View.TEXT_DIRECTION_RTL);
        } else if (baseDirection == NveRuntimeAbi.BASE_DIR_LTR) {
            tv.setTextDirection(View.TEXT_DIRECTION_LTR);
        } else {
            tv.setTextDirection(View.TEXT_DIRECTION_FIRST_STRONG);
        }
        final int h;
        final int ta;
        switch (align) {
            case NveTables.Values.TextAlign.CENTER:
                h = Gravity.CENTER_HORIZONTAL;
                ta = View.TEXT_ALIGNMENT_CENTER;
                break;
            case NveTables.Values.TextAlign.LEFT:
                h = Gravity.LEFT;
                ta = View.TEXT_ALIGNMENT_GRAVITY;
                break;
            case NveTables.Values.TextAlign.RIGHT:
                h = Gravity.RIGHT;
                ta = View.TEXT_ALIGNMENT_GRAVITY;
                break;
            case NveTables.Values.TextAlign.END:
                h = baseDirection == NveRuntimeAbi.BASE_DIR_RTL ? Gravity.LEFT : Gravity.RIGHT;
                ta = View.TEXT_ALIGNMENT_TEXT_END;
                break;
            default:
                h = baseDirection == NveRuntimeAbi.BASE_DIR_RTL ? Gravity.RIGHT : Gravity.LEFT;
                ta = View.TEXT_ALIGNMENT_TEXT_START;
                break;
        }
        tv.setGravity(Gravity.TOP | h);
        tv.setTextAlignment(ta);
    }

    /** Multi-run paragraph {@link SpannableStringBuilder} with per-run colors, backgrounds, fonts, and decorations. */
    static SpannableStringBuilder buildParagraphSpannable(
            ParagraphSlabs ps, int pSlot, int rOff, int rLen, float density) {
        final SpannableStringBuilder sb = new SpannableStringBuilder();
        for (int k = 0; k < rLen; k++) {
            final int idx = rOff + k;
            final String piece = ps.runText(pSlot, idx);
            if (piece.isEmpty()) continue;
            final int start = sb.length();
            sb.append(piece);
            final int end = sb.length();
            final boolean hidden = (ps.runFlags(idx) & NveRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0;
            final int fg = hidden ? Color.TRANSPARENT : Rgba.toArgb(ps.runColor(idx));
            sb.setSpan(new ForegroundColorSpan(fg), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            final int bg = ps.runBackground(idx);
            if (!hidden && (bg >>> 24) != 0) {
                sb.setSpan(new BackgroundColorSpan(Rgba.toArgb(bg)), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
            final float rawSize = ps.runFontSize(idx);
            final float sizePx = (Float.isFinite(rawSize) && rawSize > 0f ? rawSize : SceneSemantics.DEFAULT_FONT_SIZE) * density;
            final int weight = ps.runFontWeight(idx);
            final boolean italic = ps.runFontStyle(idx) != NveTables.Values.FontStyle.NORMAL;
            final String family = ps.runFontFamily(idx);
            final float ls = SceneSemantics.finite(ps.runLetterSpacing(idx), 0f);
            sb.setSpan(new MetricAffectingSpan() {
                @Override
                public void updateDrawState(TextPaint tp) {
                    apply(tp);
                }

                @Override
                public void updateMeasureState(TextPaint tp) {
                    apply(tp);
                }

                private void apply(TextPaint tp) {
                    tp.setTextSize(sizePx);
                    tp.setTypeface(NveTextMeasurer.typeface(weight, italic, family));
                    if (ls != 0f && sizePx > 0f) tp.setLetterSpacing((ls * density) / sizePx);
                }
            }, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            final int deco = ps.runTextDecoration(idx);
            if ((deco & NveTables.Values.TextDecoration.UNDERLINE) != 0) {
                sb.setSpan(new UnderlineSpan(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
            if ((deco & NveTables.Values.TextDecoration.LINE_THROUGH) != 0) {
                sb.setSpan(new StrikethroughSpan(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
        }
        return sb;
    }

    /** Applies non-editable native selection handles strictly for {@code UserSelect.TEXT | ALL}. */
    static void applyTextSelectable(TextView tv, ViewState st, int userSelect) {
        final boolean selectable = userSelect == NveTables.Values.UserSelect.TEXT
                || userSelect == NveTables.Values.UserSelect.ALL;
        if (st.textSelectable != selectable) {
            tv.setTextIsSelectable(selectable);
            st.textSelectable = selectable;
        }
    }

    /** Resolves effective {@code InputMode} ({@code mode} wins when non-{@code TEXT}, else falls back to {@code kind}). */
    static int effectiveInputMode(int mode, int kind) {
        if (mode != NveTables.Values.InputMode.TEXT) return mode;
        switch (kind) {
            case NveTables.Values.InputKind.EMAIL: return NveTables.Values.InputMode.EMAIL;
            case NveTables.Values.InputKind.TEL: return NveTables.Values.InputMode.TEL;
            case NveTables.Values.InputKind.URL: return NveTables.Values.InputMode.URL;
            case NveTables.Values.InputKind.NUMBER: return NveTables.Values.InputMode.DECIMAL;
            case NveTables.Values.InputKind.SEARCH: return NveTables.Values.InputMode.SEARCH;
            default: return NveTables.Values.InputMode.TEXT;
        }
    }

    /** Convenience overload with default {@code InputMode.TEXT} and unspecified autofill. */
    static int inputType(boolean secure, boolean multiline, int kind) {
        return inputType(secure, multiline, kind, NveTables.Values.InputMode.TEXT, -1);
    }

    /**
     * Android {@link InputType} of a {@code nve.text_input} row: {@code inputMode} (preferred) →
     * {@code inputKind} fallback, {@code secure}, {@code multiline}, and {@code autofill}
     * capitalization. Secure digits use {@code TYPE_CLASS_NUMBER | TYPE_NUMBER_VARIATION_PASSWORD}.
     */
    static int inputType(boolean secure, boolean multiline, int kind, int mode, int autofill) {
        final int effMode = effectiveInputMode(mode, kind);
        final boolean isSecure = secure || kind == NveTables.Values.InputKind.PASSWORD;
        int type;
        if (isSecure) {
            if (effMode == NveTables.Values.InputMode.NUMERIC
                    || effMode == NveTables.Values.InputMode.DECIMAL
                    || effMode == NveTables.Values.InputMode.TEL) {
                type = InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_VARIATION_PASSWORD;
                if (effMode == NveTables.Values.InputMode.DECIMAL) type |= InputType.TYPE_NUMBER_FLAG_DECIMAL;
            } else {
                type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD;
                if (multiline) type |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
            }
            return type;
        }
        switch (effMode) {
            case NveTables.Values.InputMode.NUMERIC:
                return InputType.TYPE_CLASS_NUMBER;
            case NveTables.Values.InputMode.DECIMAL:
                return InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_FLAG_DECIMAL;
            case NveTables.Values.InputMode.TEL:
                return InputType.TYPE_CLASS_PHONE;
            case NveTables.Values.InputMode.EMAIL:
                type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS;
                if (multiline) type |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
                return type;
            case NveTables.Values.InputMode.URL:
                type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI;
                if (multiline) type |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
                return type;
            default:
                type = InputType.TYPE_CLASS_TEXT;
                switch (autofill) {
                    case NveTables.Values.AutofillHint.NAME:
                    case NveTables.Values.AutofillHint.GIVEN_NAME:
                    case NveTables.Values.AutofillHint.FAMILY_NAME:
                    case NveTables.Values.AutofillHint.STREET_ADDRESS:
                    case NveTables.Values.AutofillHint.COUNTRY:
                        type |= InputType.TYPE_TEXT_FLAG_CAP_WORDS;
                        break;
                    case NveTables.Values.AutofillHint.EMAIL:
                    case NveTables.Values.AutofillHint.USERNAME:
                    case NveTables.Values.AutofillHint.CURRENT_PASSWORD:
                    case NveTables.Values.AutofillHint.NEW_PASSWORD:
                    case NveTables.Values.AutofillHint.ONE_TIME_CODE:
                    case NveTables.Values.AutofillHint.TEL:
                    case NveTables.Values.AutofillHint.POSTAL_CODE:
                    case NveTables.Values.AutofillHint.CC_NUMBER:
                    case NveTables.Values.AutofillHint.CC_EXP:
                    case NveTables.Values.AutofillHint.CC_CSC:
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
    static int imeOptions(boolean multiline, int kind, int mode) {
        final int effMode = effectiveInputMode(mode, kind);
        final int action = multiline
                ? EditorInfo.IME_ACTION_NONE
                : (effMode == NveTables.Values.InputMode.SEARCH || kind == NveTables.Values.InputKind.SEARCH)
                        ? EditorInfo.IME_ACTION_SEARCH
                        : EditorInfo.IME_ACTION_DONE;
        return action | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
    }

    /** Static autofill hint array for {@code NveTables.Values.AutofillHint.*}, or {@code null}. */
    static String[] autofillHints(int autofill) {
        return (autofill >= 0 && autofill < AUTOFILL_HINTS.length) ? AUTOFILL_HINTS[autofill] : null;
    }

    /** Signals Android's {@link AutofillManager} to commit/save credentials on form submit (API 26+). */
    static void commitAutofill(Context context) {
        if (Build.VERSION.SDK_INT < 26 || context == null) return;
        final AutofillManager am = context.getSystemService(AutofillManager.class);
        if (am != null) am.commit();
    }

    /**
     * Placeholder, input type (mode/kind/secure/multiline/autofill), IME options, autofill hints,
     * maxLength filter, read-only, and disabled (`nve.interaction.disabled`) from `nve.text_input`.
     */
    static void applyInput(EditText edit, ViewState st, Tables t, SceneReader s, int index) {
        final int row = s.rowOf(t.input, index);
        if (row < 0) return;
        final TableReader in = t.input;
        final String placeholder = s.text(in, row, NveTables.TextInput.PLACEHOLDER);
        final CharSequence hint = edit.getHint();
        if (!placeholder.contentEquals(hint == null ? "" : hint)) edit.setHint(placeholder.isEmpty() ? null : placeholder);
        final boolean secure = in.bool(row, NveTables.TextInput.SECURE);
        final boolean multiline = in.bool(row, NveTables.TextInput.MULTILINE);
        final int kind = in.u32(row, NveTables.TextInput.INPUT_KIND);
        final int mode = in.u32(row, NveTables.TextInput.INPUT_MODE);
        final int autofill = in.u32Or(row, NveTables.TextInput.AUTOFILL, -1);
        final int type = inputType(secure, multiline, kind, mode, autofill);
        final boolean readOnly = in.bool(row, NveTables.TextInput.READ_ONLY);
        if (st.inputType != type || st.readOnly != readOnly) {
            edit.setInputType(type);
            if (readOnly) edit.setKeyListener(null);
            st.inputType = type;
            st.readOnly = readOnly;
        }
        final int ime = imeOptions(multiline, kind, mode);
        if (st.imeOptions != ime) {
            edit.setImeOptions(ime);
            st.imeOptions = ime;
        }
        if (Build.VERSION.SDK_INT >= 26 && st.autofillHint != autofill) {
            if (autofill < 0) {
                edit.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_AUTO);
                edit.setAutofillHints((String[]) null);
            } else if (autofill == NveTables.Values.AutofillHint.OFF) {
                edit.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
                edit.setAutofillHints((String[]) null);
            } else {
                final String[] hints = autofillHints(autofill);
                edit.setImportantForAutofill(hints != null ? View.IMPORTANT_FOR_AUTOFILL_YES : View.IMPORTANT_FOR_AUTOFILL_AUTO);
                edit.setAutofillHints(hints);
            }
            st.autofillHint = autofill;
        }
        final int maxLen = in.u32(row, NveTables.TextInput.MAX_LENGTH);
        if (st.maxLength != maxLen) {
            edit.setFilters(maxLen > 0 ? new InputFilter[] { new GraphemeLengthFilter(maxLen) } : NO_FILTERS);
            st.maxLength = maxLen;
        }
        edit.setEnabled(!SceneSemantics.disabled(s, t, index));
    }

    /**
     * Pure-SDK Unicode grapheme-cluster {@link InputFilter} that enforces {@code maxLength}
     * without splitting surrogate pairs or ZWJ emoji sequences and never truncates active IME
     * composing spans (CJK / Hangul / dead-key preedit).
     */
    static final class GraphemeLengthFilter implements InputFilter {
        private final int maxGraphemes;

        GraphemeLengthFilter(int maxGraphemes) {
            this.maxGraphemes = Math.max(0, maxGraphemes);
        }

        int getMax() {
            return maxGraphemes;
        }

        @Override
        public CharSequence filter(CharSequence source, int start, int end, Spanned dest, int dstart, int dend) {
            if (maxGraphemes <= 0) return null;
            if (hasComposingSpan(source)) return null;
            if (dest instanceof Spannable) {
                final int compStart = BaseInputConnection.getComposingSpanStart((Spannable) dest);
                final int compEnd = BaseInputConnection.getComposingSpanEnd((Spannable) dest);
                if (compStart >= 0 && compEnd > compStart && !(dstart <= compStart && dend >= compEnd)) {
                    return null;
                }
            }
            final int kept = countGraphemes(dest, 0, dstart) + countGraphemes(dest, dend, dest.length());
            final int keep = maxGraphemes - kept;
            if (keep <= 0) return "";
            final int insertEnd = advanceGraphemes(source, start, end, keep);
            return insertEnd >= end ? null : source.subSequence(start, insertEnd);
        }

        private static boolean hasComposingSpan(CharSequence cs) {
            return hasActiveComposingSpan(cs);
        }

        private static int countGraphemes(CharSequence cs, int start, int end) {
            if (end <= start) return 0;
            final BreakIterator it = BreakIterator.getCharacterInstance();
            it.setText(cs.subSequence(start, end).toString());
            int count = 0;
            while (it.next() != BreakIterator.DONE) count++;
            return count;
        }

        private static int advanceGraphemes(CharSequence cs, int start, int end, int limit) {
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

    /** Returns {@code true} when {@code cs} carries an active IME {@link Spanned#SPAN_COMPOSING} span. */
    static boolean hasActiveComposingSpan(CharSequence cs) {
        return cs instanceof Spannable && BaseInputConnection.getComposingSpanStart((Spannable) cs) >= 0;
    }

    /**
     * Returns {@code text} truncated to at most {@code maxGraphemes} Unicode grapheme clusters
     * (never splitting surrogate pairs or ZWJ sequences).
     */
    static String clampGraphemes(CharSequence text, int maxGraphemes) {
        if (text == null) return "";
        final String s = text.toString();
        if (maxGraphemes <= 0) return s;
        final int end = GraphemeLengthFilter.advanceGraphemes(s, 0, s.length(), maxGraphemes);
        return end >= s.length() ? s : s.substring(0, end);
    }

    /**
     * Optionally clears active IME composing spans and clamps {@code e} in place to at most
     * {@code maxGraphemes} Unicode grapheme clusters (preserving selection bounds safely).
     */
    static void finishAndClampEditable(Editable e, int maxGraphemes, boolean forceEndComposition) {
        if (e == null) return;
        if (forceEndComposition && hasActiveComposingSpan(e)) {
            BaseInputConnection.removeComposingSpans(e);
        }
        if (maxGraphemes > 0) {
            final int end = GraphemeLengthFilter.advanceGraphemes(e, 0, e.length(), maxGraphemes);
            if (end < e.length()) {
                e.delete(end, e.length());
            }
        }
    }

    /** TalkBack node info of one view, refreshed in place each frame. */
    static final class A11y extends View.AccessibilityDelegate {
        int role = -1;
        int checked = -1;
        boolean disabled;
        String hint = "";
        String valueText = "";

        @Override
        public void onInitializeAccessibilityNodeInfo(View host, AccessibilityNodeInfo info) {
            super.onInitializeAccessibilityNodeInfo(host, info);
            final String cls = className(role);
            if (cls != null) info.setClassName(cls);
            info.setEnabled(!disabled);
            if (checked >= 0) { info.setCheckable(true); setChecked(info, checked); }
            if (Build.VERSION.SDK_INT >= 28 && role == NveTables.Values.AriaRole.HEADING) info.setHeading(true);
            if (Build.VERSION.SDK_INT >= 26 && !hint.isEmpty()) info.setHintText(hint);
            if (Build.VERSION.SDK_INT >= 30 && !valueText.isEmpty()) info.setStateDescription(valueText);
        }
    }

    // API 36 AccessibilityNodeInfo.setChecked(int) (FALSE=0, TRUE=1, PARTIAL=2); reflective for compileSdk 35.
    private static final Method A11Y_SET_CHECKED_INT = findSetCheckedInt();
    private static Method findSetCheckedInt() {
        if (Build.VERSION.SDK_INT < 36) return null;
        try { return AccessibilityNodeInfo.class.getMethod("setChecked", int.class); }
        catch (NoSuchMethodException ignored) { return null; }
    }
    @SuppressWarnings("deprecation")
    private static void setChecked(AccessibilityNodeInfo info, int checked) {
        if (A11Y_SET_CHECKED_INT != null) {
            int s = checked == NveTables.Values.AriaTriState.TRUE ? 1 : checked == NveTables.Values.AriaTriState.MIXED ? 2 : 0;
            try { A11Y_SET_CHECKED_INT.invoke(info, s); return; } catch (ReflectiveOperationException ignored) {}
        }
        info.setChecked(checked == NveTables.Values.AriaTriState.TRUE);
    }

    /** Label, hint, role, heading, hidden, checked / selected, disabled, and test id for TalkBack. */
    static void applyAccessibility(View view, ViewState st, Tables t, SceneReader s, int index, boolean interactive) {
        applyAccessibility(view, st, t, s, index, interactive, false);
    }

    /**
     * Label, hint, role, heading, hidden, checked / selected, disabled, and test id for TalkBack.
     * When {@code preserveDefaultLabel} is {@code true} (native view components), never clears a
     * view's own content description unless NVE previously applied an {@code Accessibility.LABEL}.
     */
    static void applyAccessibility(
            View view, ViewState st, Tables t, SceneReader s, int index, boolean interactive,
            boolean preserveDefaultLabel) {
        final int row = s.rowOf(t.accessibility, index);
        final int idRow = s.rowOf(t.debugId, index);
        view.setTag(idRow < 0 ? null : s.text(t.debugId, idRow, NveTables.DebugId.TEST_ID));
        final boolean disabled = SceneSemantics.disabled(s, t, index);
        if (!(view instanceof EditText)) view.setEnabled(!disabled);  // inputs: `applyInput`
        if (row < 0) {
            if (!preserveDefaultLabel || st.hasA11yLabel) {
                view.setContentDescription(null);
                st.hasA11yLabel = false;
            }
            view.setAccessibilityDelegate(null);
            view.setSelected(false);
            view.setImportantForAccessibility(interactive ? View.IMPORTANT_FOR_ACCESSIBILITY_YES : View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
            return;
        }
        final TableReader a = t.accessibility;
        final String label = s.text(a, row, NveTables.Accessibility.LABEL);
        final A11y d = st.a11y;
        d.hint = s.text(a, row, NveTables.Accessibility.HINT);
        d.valueText = s.text(a, row, NveTables.Accessibility.VALUE_TEXT);
        d.role = a.u32Or(row, NveTables.Accessibility.ROLE, -1);
        d.checked = a.u32Or(row, NveTables.Accessibility.CHECKED, -1);
        d.disabled = disabled;
        if (!label.isEmpty()) {
            view.setContentDescription(label);
            st.hasA11yLabel = true;
        } else if (!preserveDefaultLabel || st.hasA11yLabel) {
            view.setContentDescription(null);
            st.hasA11yLabel = false;
        }
        view.setImportantForAccessibility(a.bool(row, NveTables.Accessibility.HIDDEN)
                ? View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS : View.IMPORTANT_FOR_ACCESSIBILITY_YES);
        view.setSelected(a.u32Or(row, NveTables.Accessibility.SELECTED, -1) == NveTables.Values.AriaTriState.TRUE);
        view.setAccessibilityDelegate(d);
    }

    static int px(float dp, float density) { return Float.isFinite(dp) ? Math.round(dp * density) : 0; }

    static void detach(View v) {
        final ViewParent p = v.getParent();
        if (p instanceof ViewGroup) ((ViewGroup) p).removeView(v);
    }

    /** Unwraps {@link ContextWrapper} chains to find the hosting {@link Activity}, or {@code null}. */
    static Activity findActivity(Context context) {
        Context c = context;
        while (c instanceof ContextWrapper) {
            if (c instanceof Activity) return (Activity) c;
            c = ((ContextWrapper) c).getBaseContext();
        }
        return null;
    }

    private static String className(int role) {
        switch (role) {
            case NveTables.Values.AriaRole.BUTTON:
            case NveTables.Values.AriaRole.LINK: return Button.class.getName();
            case NveTables.Values.AriaRole.CHECKBOX: return CheckBox.class.getName();
            case NveTables.Values.AriaRole.SWITCH: return Switch.class.getName();
            case NveTables.Values.AriaRole.RADIO: return RadioButton.class.getName();
            case NveTables.Values.AriaRole.IMAGE: return ImageView.class.getName();
            default: return null;
        }
    }
}
