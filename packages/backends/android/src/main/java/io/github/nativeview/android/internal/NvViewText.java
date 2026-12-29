package io.github.nativeview.android.internal;

import android.content.Context;
import android.os.Build;
import android.text.Layout;
import android.text.StaticLayout;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.TextView;

import io.github.nativeview.host.FontSettings;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.ParagraphSlabs;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.SceneSemantics.Tables;
import io.github.nativeview.host.SceneSemantics.TextStyle;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

/**
 * Applies a node's published text ({@code nv.text}, inherited {@code nv.typography}, compiled
 * paragraph runs) to its Android {@link TextView}s: leaf text, a container's own text, paragraph
 * layout, selection, measurement handoff, and repaints when a font settings resource republishes.
 */
public final class NvViewText {
    /**
     * Enables explicit-hyphen (`'-'`) breaks in AOSP Minikin without dictionary hyphenating prose
     * (`BREAK_STRATEGY_SIMPLE` wraps at spaces first and only invokes `Hyphenator` when a single
     * token exceeds the line width; `Hyphenator` skips patterns on tokens containing `'-'`).
     */
    static final int HYPHENATION_FREQUENCY = Build.VERSION.SDK_INT >= 33
            ? Layout.HYPHENATION_FREQUENCY_NORMAL_FAST : Layout.HYPHENATION_FREQUENCY_NORMAL;

    private NvViewText() {}

    /** Applies identical break strategy, hyphenation, and API 35 bounds flags to measurement layouts. */
    static StaticLayout.Builder configureLayoutBuilder(StaticLayout.Builder b) {
        b.setBreakStrategy(Layout.BREAK_STRATEGY_SIMPLE)
                .setHyphenationFrequency(HYPHENATION_FREQUENCY)
                .setIncludePad(false);
        if (Build.VERSION.SDK_INT >= 35) b.setUseBoundsForWidth(false);
        return b;
    }

    public static TextView createTextView(Context context) {
        return new NvTextView(context);
    }

    /** Re-applies {@code n}'s text when a font settings resource it painted with republished. */
    static void syncDirtyText(
            NvViewNode n, SceneReader s, Tables t, TextStyle st, int idx, float density, float fontScale, FrameHost surface) {
        if (n.view instanceof NvTextView) {
            final NvTextView tv = (NvTextView) n.view;
            if (tv.hasDirtyStyleSettings(s)) {
                applyText(tv, st.resolve(s, t, idx), s.facts().layoutDirectionAt(idx), fontScale, s, surface);
            }
            if (tv.hasDirtyRunSettings(s)) {
                syncLeafText(tv, s, t, idx, density, fontScale, surface);
            }
        }
        if (n.ownText instanceof NvTextView) {
            final NvTextView tv = (NvTextView) n.ownText;
            if (tv.hasDirtyStyleSettings(s)) {
                applyText(tv, st.resolve(s, t, idx), s.facts().layoutDirectionAt(idx), fontScale, s, surface);
            }
            if (s.paragraphSlot(idx) >= 0 && tv.hasDirtyRunSettings(s)) {
                syncLeafText(tv, s, t, idx, density, fontScale, surface);
            }
        }
    }

    public static void syncLeafText(TextView tv, SceneReader s, Tables tables, int i, float density, float fontScale, FrameHost surface) {
        final int pSlot = s.paragraphSlot(i);
        final NvTextView nvTv = tv instanceof NvTextView ? (NvTextView) tv : null;
        if (pSlot >= 0) {
            final ParagraphSlabs ps = s.paragraphs();
            if (nvTv != null) nvTv.setAccessibilityText(ps.isTruncated(pSlot) ? ps.fullText(pSlot) : null);
            applyParagraphLayout(tv, ps.textAlign(pSlot), ps.baseDirection(pSlot));
            final int rOff = ps.runOffset(pSlot), rLen = ps.runCount(pSlot);
            if (rLen > 0) {
                if (nvTv != null) {
                    nvTv.setPlainTextMode(false);
                    nvTv.recordRunSettingsRes(ps, rOff, rLen);
                }
                tv.setText(NvTextView.buildParagraphSpannable(ps, pSlot, rOff, rLen, density, fontScale, surface));
            } else {
                if (nvTv != null) {
                    nvTv.setPlainTextMode(true);
                    nvTv.clearRunSettingsRes();
                }
                final String text = ps.text(pSlot);
                if (!text.contentEquals(tv.getText())) tv.setText(text);
            }
        } else {
            if (nvTv != null) {
                nvTv.setAccessibilityText(null);
                nvTv.setPlainTextMode(true);
                nvTv.clearRunSettingsRes();
            }
            final String raw = s.text(tables.text, s.rowOf(tables.text, i), NvTables.Text.TEXT);
            final String text = SceneSemantics.applyInheritedTextTransform(s, tables, i, raw);
            if (!text.contentEquals(tv.getText())) tv.setText(text);
        }
    }

    /** Keeps a container/scroll node's owned {@link TextView} synced with its paragraph or {@code nv.text} + {@code nv.typography}. */
    public static void syncOwnText(
            Context context, NvViewPreallocPool prealloc, NvViewNode n, SceneReader s, Tables t,
            int index, TextStyle st, boolean pressable, float density, float fontScale, FrameHost surface) {
        final boolean isPara = n.content != null && s.paragraphSlot(index) >= 0;
        final String text = isPara ? "" : (n.content != null ? SceneSemantics.ownTextOf(s, t, index) : "");
        if (!isPara && text.isEmpty()) {
            if (n.ownText != null) { NvViewStyle.detach(n.ownText); n.ownText = null; }
            return;
        }
        if (n.ownText == null) {
            n.ownText = prealloc != null ? prealloc.acquireText(context) : createTextView(context);
            n.ownText.setLayoutParams(new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT, Gravity.TOP | Gravity.START));
        }
        applyText(n.ownText, st.resolve(s, t, index), s.facts().layoutDirectionAt(index), fontScale, s, surface);
        n.ownText.setEnabled(!SceneSemantics.disabled(s, t, index));
        n.ownText.setImportantForAccessibility(
                n.style.hasA11yLabel ? View.IMPORTANT_FOR_ACCESSIBILITY_NO : View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
        final boolean sel = !pressable
                && (st.userSelect == NvTables.Values.UserSelect.TEXT || st.userSelect == NvTables.Values.UserSelect.ALL);
        if (n.ownText.isTextSelectable() != sel) {
            n.ownText.setTextIsSelectable(sel);
            if (!sel) {
                n.ownText.setClickable(false);
                n.ownText.setFocusable(false);
                n.ownText.setFocusableInTouchMode(false);
            }
        }
        if (isPara) syncLeafText(n.ownText, s, t, index, density, fontScale, surface);
        else if (!text.contentEquals(n.ownText.getText())) n.ownText.setText(text);
    }

    public static void applyText(TextView tv, TextStyle st, int layoutDir, float fontScale) {
        applyText(tv, st, layoutDir, fontScale, null, null);
    }

    public static void applyText(
            TextView tv, TextStyle st, int layoutDir, float fontScale, SceneReader s, FrameHost surface) {
        if (tv instanceof NvTextView) {
            ((NvTextView) tv).applyTextStyleIfChanged(st, layoutDir, fontScale, s, surface);
            return;
        }
        final float effScale = Float.isFinite(fontScale) && fontScale > 0f ? fontScale : 1f;
        tv.setTextColor(Rgba.toArgb(st.color));
        tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, st.fontSize * effScale);  // sanitized by SceneSemantics
        tv.setTypeface(NvTextMeasurer.typeface(st.fontWeight, st.italic, FontSettings.resolveTextRes(surface, st.fontFamily)));
        tv.setLetterSpacing(st.letterSpacing != 0f && st.fontSize > 0f ? st.letterSpacing / st.fontSize : 0f);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            tv.setFontVariationSettings(FontSettings.resolveAndroidSettings(surface, st.fontVariations, false));
        }
        tv.setFontFeatureSettings(FontSettings.resolveAndroidSettings(surface, st.fontFeatures, true));
        applyParagraphLayoutRaw(tv, st.align, layoutDir == NvRuntimeAbi.LAYOUT_DIR_RTL
                ? NvRuntimeAbi.BASE_DIR_RTL : NvRuntimeAbi.BASE_DIR_LTR);
    }

    public static void applyParagraphLayout(TextView tv, int align, int baseDirection) {
        if (tv instanceof NvTextView) ((NvTextView) tv).applyParagraphLayoutIfChanged(align, baseDirection);
        else applyParagraphLayoutRaw(tv, align, baseDirection);
    }

    static void applyParagraphLayoutRaw(TextView tv, int align, int baseDirection) {
        tv.setTextDirection(baseDirection == NvRuntimeAbi.BASE_DIR_RTL ? View.TEXT_DIRECTION_RTL
                : baseDirection == NvRuntimeAbi.BASE_DIR_LTR ? View.TEXT_DIRECTION_LTR : View.TEXT_DIRECTION_FIRST_STRONG);
        final int h, ta;
        switch (align) {
            case NvTables.Values.TextAlign.CENTER: h = Gravity.CENTER_HORIZONTAL; ta = View.TEXT_ALIGNMENT_CENTER; break;
            case NvTables.Values.TextAlign.LEFT: h = Gravity.LEFT; ta = View.TEXT_ALIGNMENT_GRAVITY; break;
            case NvTables.Values.TextAlign.RIGHT: h = Gravity.RIGHT; ta = View.TEXT_ALIGNMENT_GRAVITY; break;
            case NvTables.Values.TextAlign.END:
                h = baseDirection == NvRuntimeAbi.BASE_DIR_RTL ? Gravity.LEFT : Gravity.RIGHT;
                ta = View.TEXT_ALIGNMENT_TEXT_END; break;
            default:
                h = baseDirection == NvRuntimeAbi.BASE_DIR_RTL ? Gravity.RIGHT : Gravity.LEFT;
                ta = View.TEXT_ALIGNMENT_TEXT_START; break;
        }
        tv.setGravity(Gravity.TOP | h);
        tv.setTextAlignment(ta);
    }

    /** Resets cached style/handoff state on any {@link NvTextView} owned by {@code n}. */
    public static void resetTextNode(NvViewNode n, boolean resetStyles) {
        if (n.view instanceof NvTextView) {
            if (resetStyles) ((NvTextView) n.view).resetStyleCache();
            else ((NvTextView) n.view).clearHandedOffLayout();
        }
        if (n.ownText instanceof NvTextView) {
            if (resetStyles) ((NvTextView) n.ownText).resetStyleCache();
            else ((NvTextView) n.ownText).clearHandedOffLayout();
        }
    }

    /** Binds handed-off {@link android.text.StaticLayout}s to {@code n.view} and {@code n.ownText}. */
    public static void bindTextHandoff(NvViewNode n, NvTextMeasurer measurer, int widthPx) {
        if (measurer == null) return;
        if (n.view instanceof NvTextView) ((NvTextView) n.view).bindHandoffFrom(measurer, widthPx);
        if (n.ownText instanceof NvTextView) ((NvTextView) n.ownText).bindHandoffFrom(measurer, widthPx);
    }

    public static void applyTextSelectable(TextView tv, NvViewStyle.ViewState st, int userSelect) {
        final boolean selectable = userSelect == NvTables.Values.UserSelect.TEXT || userSelect == NvTables.Values.UserSelect.ALL;
        if (st.textSelectable != selectable) { tv.setTextIsSelectable(selectable); st.textSelectable = selectable; }
    }
}
