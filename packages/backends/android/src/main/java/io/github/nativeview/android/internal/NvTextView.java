package io.github.nativeview.android.internal;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.os.Build;
import android.text.Layout;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.StaticLayout;
import android.text.TextDirectionHeuristic;
import android.text.TextDirectionHeuristics;
import android.text.TextPaint;
import android.text.style.BackgroundColorSpan;
import android.text.style.ForegroundColorSpan;
import android.text.style.MetricAffectingSpan;
import android.text.style.StrikethroughSpan;
import android.text.style.UnderlineSpan;
import android.util.TypedValue;
import android.view.MotionEvent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.TextView;

import io.github.nativeview.host.FontVariations;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.ParagraphSlabs;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.SceneSemantics.TextStyle;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.util.Objects;

/**
 * {@link TextView} subclass that reuses off-main-thread measured {@link StaticLayout} instances
 * handed off by {@link NvTextMeasurer} for non-selectable text (eliminating duplicate
 * {@code StaticLayout.Builder} work on first measure/draw) and dirty-gates style setters so
 * unchanged truncated or selectable text avoids redundant relayouts on attach/update.
 */
public final class NvTextView extends TextView implements NvBoxViews.PointerEventsTarget, NvBoxViews.ClipShapeTarget {
    private CharSequence accessibilityText;
    private final java.util.function.Consumer<Canvas> superDraw = super::draw;
    private final NvBoxViews.ClipShapeHelper clipHelper = new NvBoxViews.ClipShapeHelper();
    private boolean pointerEventsNone;
    private StaticLayout handedOffLayout;
    private int handedOffEpoch = -1;
    private int handedOffWidthPx = -1;
    public int directDrawCount;

    private boolean styleInitialized;
    private int lastColorArgb;
    private int lastFontSizeBits;
    private int lastFontWeight;
    private boolean lastItalic;
    private String lastFontFamily = "";
    private int lastLetterSpacingBits;
    private int lastAlign = Integer.MIN_VALUE;
    private int lastBaseDir = Integer.MIN_VALUE;
    private int lastFontVarRes;
    private String lastFontVarSettings;
    private int[] lastRunFontVarRes;
    private float resolvedFontSizeDp;
    private int resolvedFontWeight = 400;
    private boolean resolvedItalic;
    private String resolvedFontFamily = "";
    private float resolvedLetterSpacing;
    private int resolvedAlign = NvTables.Values.TextAlign.START;
    private int resolvedBaseDir = NvRuntimeAbi.BASE_DIR_LTR;
    private boolean plainTextMode = true;

    public NvTextView(Context context) {
        super(context);
        setIncludeFontPadding(false);
        setPadding(0, 0, 0, 0);
        setBreakStrategy(Layout.BREAK_STRATEGY_SIMPLE);
        setHyphenationFrequency(Layout.HYPHENATION_FREQUENCY_NONE);
        if (Build.VERSION.SDK_INT >= 35) setUseBoundsForWidth(false);
    }

    @Override public void setPointerEventsNone(boolean none) { pointerEventsNone = none; }
    @Override public boolean isPointerEventsNone() { return pointerEventsNone; }
    @Override public void setClipShape(byte[] shapeBytes, float density) { clipHelper.set(this, shapeBytes, density); }
    @Override public boolean dispatchTouchEvent(MotionEvent ev) {
        return !pointerEventsNone && clipHelper.containsTouch(this, ev) && super.dispatchTouchEvent(ev);
    }
    @Override public void draw(Canvas canvas) { clipHelper.draw(this, canvas, 0f, 0f, superDraw); }

    int lastFontVarRes() { return lastFontVarRes; }

    boolean applyTextStyleIfChanged(TextStyle st, int layoutDir, float fontScale) {
        return applyTextStyleIfChanged(st, layoutDir, fontScale, null, null);
    }

    boolean applyTextStyleIfChanged(
            TextStyle st, int layoutDir, float fontScale, SceneReader s, FrameHost surface) {
        final int argb = Rgba.toArgb(st.color);
        final float effScale = Float.isFinite(fontScale) && fontScale > 0f ? fontScale : 1f;
        final float scaledDip = st.fontSize * effScale;
        final int fsBits = Float.floatToRawIntBits(scaledDip);
        final String family = "";
        final float ls = st.letterSpacing != 0f && st.fontSize > 0f ? st.letterSpacing / st.fontSize : 0f;
        final int lsBits = Float.floatToRawIntBits(ls);
        final int baseDir = layoutDir == NvRuntimeAbi.LAYOUT_DIR_RTL
                ? NvRuntimeAbi.BASE_DIR_RTL : NvRuntimeAbi.BASE_DIR_LTR;

        boolean layoutChanged = false;
        if (!styleInitialized || lastColorArgb != argb) {
            setTextColor(argb);
            lastColorArgb = argb;
        }
        if (!styleInitialized || lastFontSizeBits != fsBits) {
            setTextSize(TypedValue.COMPLEX_UNIT_DIP, scaledDip);
            lastFontSizeBits = fsBits;
            resolvedFontSizeDp = st.fontSize;
            layoutChanged = true;
        }
        boolean typefaceChanged = false;
        if (!styleInitialized || lastFontWeight != st.fontWeight || lastItalic != st.italic
                || !lastFontFamily.equals(family)) {
            setTypeface(NvTextMeasurer.typeface(st.fontWeight, st.italic, family));
            lastFontWeight = st.fontWeight;
            lastItalic = st.italic;
            lastFontFamily = family;
            resolvedFontWeight = st.fontWeight;
            resolvedItalic = st.italic;
            resolvedFontFamily = family;
            typefaceChanged = true;
            layoutChanged = true;
        }
        if (!styleInitialized || lastLetterSpacingBits != lsBits) {
            setLetterSpacing(ls);
            lastLetterSpacingBits = lsBits;
            resolvedLetterSpacing = st.letterSpacing;
            layoutChanged = true;
        }
        if (applyFontVariationsIfChanged(st.fontVariations, s, surface)) {
            layoutChanged = true;
        } else if (typefaceChanged && lastFontVarSettings != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            setFontVariationSettings(lastFontVarSettings);
        }
        if (applyParagraphLayoutIfChanged(st.align, baseDir)) {
            layoutChanged = true;
        }
        styleInitialized = true;
        if (layoutChanged) clearHandedOffLayout();
        return layoutChanged;
    }

    private boolean applyFontVariationsIfChanged(int fvRes, SceneReader s, FrameHost surface) {
        if (fvRes == 0) {
            if (lastFontVarRes == 0 && lastFontVarSettings == null) return false;
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) setFontVariationSettings(null);
            lastFontVarRes = 0;
            lastFontVarSettings = null;
            return true;
        }
        if (surface == null) return false;
        if (styleInitialized && lastFontVarRes == fvRes && (s == null || !s.isResourceDirty(fvRes))) {
            return false;
        }
        final ByteBuffer raw = surface.resource(fvRes);
        final FontVariations fv = raw != null && FontVariations.KIND.equals(surface.resourceKind())
                ? FontVariations.decode(raw) : null;
        final String next = fv != null ? fv.toAndroidSettings() : null;
        lastFontVarRes = fvRes;
        if (Objects.equals(lastFontVarSettings, next)) return false;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) setFontVariationSettings(next);
        lastFontVarSettings = next;
        return true;
    }

    boolean applyParagraphLayoutIfChanged(int align, int baseDir) {
        if (lastAlign == align && lastBaseDir == baseDir) return false;
        lastAlign = align;
        lastBaseDir = baseDir;
        resolvedAlign = align;
        resolvedBaseDir = baseDir;
        NvViewStyle.applyParagraphLayoutRaw(this, align, baseDir);
        clearHandedOffLayout();
        return true;
    }

    void setPlainTextMode(boolean plain) {
        if (plainTextMode != plain) {
            plainTextMode = plain;
            clearHandedOffLayout();
        }
    }

    private boolean canUseHandoffGeometry() {
        return !isTextSelectable()
                && plainTextMode
                && lastFontVarSettings == null
                && getMaxLines() == Integer.MAX_VALUE
                && getPaddingLeft() == 0 && getPaddingRight() == 0
                && getPaddingTop() == 0 && getPaddingBottom() == 0;
    }

    void bindHandoffFrom(NvTextMeasurer measurer, int widthPx) {
        if (measurer == null || !canUseHandoffGeometry() || widthPx <= 0) {
            clearHandedOffLayout();
            return;
        }
        final int epoch = measurer.cacheEpoch();
        if (handedOffLayout != null && handedOffEpoch == epoch && handedOffWidthPx == widthPx) return;
        final CharSequence cs = getText();
        if (cs == null || cs.length() == 0) {
            clearHandedOffLayout();
            return;
        }
        final StaticLayout owned = measurer.takePlainHandoff(
                cs.toString(), resolvedFontSizeDp, resolvedFontWeight, resolvedItalic,
                resolvedFontFamily, resolvedLetterSpacing, resolvedAlign, resolvedBaseDir, widthPx);
        handedOffLayout = owned;
        handedOffEpoch = owned != null ? epoch : -1;
        handedOffWidthPx = owned != null ? widthPx : -1;
    }

    void clearHandedOffLayout() {
        handedOffLayout = null;
        handedOffEpoch = -1;
        handedOffWidthPx = -1;
    }

    public void resetStyleCache() {
        styleInitialized = false;
        lastAlign = Integer.MIN_VALUE;
        lastBaseDir = Integer.MIN_VALUE;
        lastFontVarRes = 0;
        lastFontVarSettings = null;
        lastRunFontVarRes = null;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) setFontVariationSettings(null);
        clearHandedOffLayout();
    }

    void recordRunFontVarRes(ParagraphSlabs ps, int rOff, int rLen) {
        boolean any = false;
        for (int k = 0; k < rLen; k++) {
            if (ps.runFontVariations(rOff + k) != 0) { any = true; break; }
        }
        if (!any) { lastRunFontVarRes = null; return; }
        final int[] ids = new int[rLen];
        for (int k = 0; k < rLen; k++) ids[k] = ps.runFontVariations(rOff + k);
        lastRunFontVarRes = ids;
    }

    void clearRunFontVarRes() { lastRunFontVarRes = null; }

    boolean hasDirtyRunFontVar(SceneReader s) {
        final int[] ids = lastRunFontVarRes;
        if (ids == null) return false;
        for (int id : ids) {
            if (id != 0 && s.isResourceDirty(id)) return true;
        }
        return false;
    }

    public boolean hasHandedOffLayout() {
        return handedOffLayout != null;
    }

    /**
     * Sets the logical text accessibility services read while the painted text is a
     * {@code text-overflow} cut of it ({@code null} = the painted text is the full text).
     */
    public void setAccessibilityText(CharSequence text) {
        accessibilityText = text;
    }

    public CharSequence accessibilityText() {
        return accessibilityText;
    }

    @Override
    public void onInitializeAccessibilityNodeInfo(AccessibilityNodeInfo info) {
        super.onInitializeAccessibilityNodeInfo(info);
        if (accessibilityText != null) info.setText(accessibilityText);
    }

    @Override
    public void setText(CharSequence text, BufferType type) {
        clearHandedOffLayout();
        super.setText(text, type);
    }

    @Override
    public void setTextIsSelectable(boolean selectable) {
        if (selectable) clearHandedOffLayout();
        super.setTextIsSelectable(selectable);
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        if (handedOffLayout != null && canUseHandoffGeometry()
                && MeasureSpec.getMode(widthMeasureSpec) == MeasureSpec.EXACTLY
                && MeasureSpec.getMode(heightMeasureSpec) == MeasureSpec.EXACTLY
                && MeasureSpec.getSize(widthMeasureSpec) == handedOffWidthPx) {
            setMeasuredDimension(
                    MeasureSpec.getSize(widthMeasureSpec),
                    MeasureSpec.getSize(heightMeasureSpec));
            return;
        }
        super.onMeasure(widthMeasureSpec, heightMeasureSpec);
    }

    @Override
    protected void onDraw(Canvas canvas) {
        final StaticLayout layout = handedOffLayout;
        if (layout != null && canUseHandoffGeometry() && getWidth() == handedOffWidthPx) {
            // Exclusively owned by this view via NvTextMeasurer.takePlainHandoff: no cross-view or
            // cross-thread aliasing on its TextPaint.
            layout.getPaint().setColor(getCurrentTextColor());
            layout.draw(canvas);
            directDrawCount++;
            return;
        }
        super.onDraw(canvas);
    }

    /** Multi-run paragraph {@link SpannableStringBuilder} with per-run colors, backgrounds, fonts, variations, and decorations. */
    static SpannableStringBuilder buildParagraphSpannable(
            ParagraphSlabs ps, int pSlot, int rOff, int rLen, float density, float fontScale, FrameHost surface) {
        final SpannableStringBuilder sb = new SpannableStringBuilder();
        for (int k = 0; k < rLen; k++) {
            final int idx = rOff + k;
            final String piece = ps.runText(pSlot, idx);
            if (piece.isEmpty()) continue;
            final int start = sb.length();
            sb.append(piece);
            final int end = sb.length();
            final boolean hidden = (ps.runFlags(idx) & NvRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0;
            final int fg = hidden ? Color.TRANSPARENT : Rgba.toArgb(ps.runColor(idx));
            sb.setSpan(new ForegroundColorSpan(fg), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            final int bg = ps.runBackground(idx);
            if (!hidden && (bg >>> 24) != 0) {
                sb.setSpan(new BackgroundColorSpan(Rgba.toArgb(bg)), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
            String fvSettings = null;
            final int fvRes = ps.runFontVariations(idx);
            if (fvRes != 0 && surface != null) {
                final ByteBuffer raw = surface.resource(fvRes);
                final FontVariations fv = raw != null && FontVariations.KIND.equals(surface.resourceKind())
                        ? FontVariations.decode(raw) : null;
                if (fv != null) fvSettings = fv.toAndroidSettings();
            }
            sb.setSpan(
                    new RunMetricSpan(
                            ps.runFontSize(idx), ps.runFontWeight(idx),
                            ps.runFontStyle(idx) != NvTables.Values.FontStyle.NORMAL,
                            ps.runFontFamily(idx), fvSettings, ps.runLetterSpacing(idx), density, fontScale),
                    start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            final int deco = ps.runTextDecoration(idx);
            if ((deco & NvTables.Values.TextDecoration.UNDERLINE) != 0) {
                sb.setSpan(new UnderlineSpan(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
            if ((deco & NvTables.Values.TextDecoration.LINE_THROUGH) != 0) {
                sb.setSpan(new StrikethroughSpan(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
        }
        return sb;
    }

    /** Shared per-run typography span used by both measurement and rendered paragraph {@link SpannableStringBuilder}s. */
    public static final class RunMetricSpan extends MetricAffectingSpan {
        private final float sizePx;
        private final int weight;
        private final boolean italic;
        private final String family;
        public final String fontVariations;
        private final float letterSpacingEm;

        RunMetricSpan(float sizeDp, int weight, boolean italic, String family, String fontVariations,
                      float letterSpacingDp, float density, float fontScale) {
            final float effSize = Float.isFinite(sizeDp) && sizeDp > 0f ? sizeDp : SceneSemantics.DEFAULT_FONT_SIZE;
            this.sizePx = effSize * density * fontScale;
            this.weight = weight;
            this.italic = italic;
            this.family = family != null ? family : "";
            this.fontVariations = fontVariations != null && !fontVariations.isEmpty() ? fontVariations : null;
            final float ls = SceneSemantics.finite(letterSpacingDp, 0f);
            this.letterSpacingEm = ls != 0f && effSize > 0f ? ls / effSize : 0f;
        }

        @Override public void updateDrawState(TextPaint tp) { apply(tp); }
        @Override public void updateMeasureState(TextPaint tp) { apply(tp); }

        private void apply(TextPaint tp) {
            tp.setTextSize(sizePx);
            tp.setTypeface(NvTextMeasurer.typeface(weight, italic, family));
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) tp.setFontVariationSettings(fontVariations);
            if (letterSpacingEm != 0f) tp.setLetterSpacing(letterSpacingEm);
        }
    }

    static SpannableStringBuilder buildMeasureSpannable(
            String text, int[] runStarts, int[] runEnds, float[] fontSizes, int[] fontWeights,
            int[] fontStyles, String[] fontFamilies, String[] fontVariations, float[] letterSpacings,
            float density, float fontScale) {
        final SpannableStringBuilder sb = new SpannableStringBuilder(text);
        final int len = text.length();
        for (int k = 0; k < runStarts.length; k++) {
            final int start = Math.max(0, Math.min(runStarts[k], len));
            final int end = Math.max(start, Math.min(runEnds[k], len));
            if (end <= start) continue;
            final String family = fontFamilies != null && k < fontFamilies.length ? fontFamilies[k] : "";
            final String fv = fontVariations != null && k < fontVariations.length ? fontVariations[k] : null;
            sb.setSpan(
                    new RunMetricSpan(fontSizes[k], fontWeights[k], fontStyles[k] != NvTables.Values.FontStyle.NORMAL,
                            family, fv, letterSpacings[k], density, fontScale),
                    start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        }
        return sb;
    }

    static Layout.Alignment layoutAlignment(int textAlign, int baseDirection) {
        final boolean rtl = baseDirection == NvRuntimeAbi.BASE_DIR_RTL;
        switch (textAlign) {
            case NvTables.Values.TextAlign.CENTER: return Layout.Alignment.ALIGN_CENTER;
            case NvTables.Values.TextAlign.END: return Layout.Alignment.ALIGN_OPPOSITE;
            case NvTables.Values.TextAlign.LEFT: return rtl ? Layout.Alignment.ALIGN_OPPOSITE : Layout.Alignment.ALIGN_NORMAL;
            case NvTables.Values.TextAlign.RIGHT: return rtl ? Layout.Alignment.ALIGN_NORMAL : Layout.Alignment.ALIGN_OPPOSITE;
            default: return Layout.Alignment.ALIGN_NORMAL;
        }
    }

    static TextDirectionHeuristic textDirection(int baseDirection) {
        if (baseDirection == NvRuntimeAbi.BASE_DIR_RTL) return TextDirectionHeuristics.RTL;
        if (baseDirection == NvRuntimeAbi.BASE_DIR_LTR) return TextDirectionHeuristics.LTR;
        return TextDirectionHeuristics.FIRSTSTRONG_LTR;
    }

    static float longestWordSpanned(TextPaint paint, SpannableStringBuilder sb, int maxWrapPx) {
        float longest = 0f;
        int start = 0;
        final int len = sb.length();
        for (int i = 0; i <= len; i++) {
            if (i == len || Character.isWhitespace(sb.charAt(i))) {
                if (i > start) {
                    final StaticLayout l = StaticLayout.Builder.obtain(sb, start, i, paint, maxWrapPx)
                            .setIncludePad(false).build();
                    if (l.getLineCount() > 0) longest = Math.max(longest, l.getLineWidth(0));
                }
                start = i + 1;
            }
        }
        return longest;
    }

    static float longestWord(TextPaint paint, String text) {
        float longest = 0f;
        int start = 0;
        for (int i = 0; i <= text.length(); i++) {
            if (i == text.length() || Character.isWhitespace(text.charAt(i))) {
                if (i > start) longest = Math.max(longest, paint.measureText(text, start, i));
                start = i + 1;
            }
        }
        return longest;
    }
}
