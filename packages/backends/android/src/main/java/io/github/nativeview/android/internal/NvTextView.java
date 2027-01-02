package io.github.nativeview.android.internal;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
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

import io.github.nativeview.host.DecorationStroke;
import io.github.nativeview.host.FontSettings;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.ParagraphRuns;
import io.github.nativeview.host.ParagraphSlabs;
import io.github.nativeview.host.ParagraphView;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.SceneSemantics.TextStyle;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;


/**
 * {@link TextView} subclass that reuses off-main-thread measured {@link StaticLayout} instances
 * handed off by {@link NvTextMeasurer} for non-selectable text (eliminating duplicate
 * {@code StaticLayout.Builder} work on first measure/draw) and dirty-gates style setters so
 * unchanged truncated or selectable text avoids redundant relayouts on attach/update.
 */
public final class NvTextView extends TextView implements NvBoxViews.PointerEventsTarget, NvBoxViews.ClipShapeTarget, NvBoxViews.MaskImageTarget {
    private CharSequence accessibilityText;
    private final java.util.function.Consumer<Canvas> superDraw = super::draw;
    private final NvBoxViews.ClipShapeHelper clipHelper = new NvBoxViews.ClipShapeHelper();
    private final java.util.function.Consumer<Canvas> drawClipped = c -> clipHelper.draw(this, c, 0f, 0f, superDraw);
    private final NvViewBlendMask.MaskHelper maskHelper = new NvViewBlendMask.MaskHelper();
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
    private final FontSettings.Applied variations = new FontSettings.Applied();
    private final FontSettings.Applied features = new FontSettings.Applied();
    private int[] lastRunSettingsRes;
    private float resolvedFontSizeDp;
    private int lastFontFamilyRes;
    private int resolvedFontWeight = 400;
    private boolean resolvedItalic;
    private String resolvedFontFamily = "";
    private float resolvedLetterSpacing;
    private int resolvedAlign = NvTables.Values.TextAlign.START;
    private int resolvedBaseDir = NvRuntimeAbi.BASE_DIR_LTR;
    private int resolvedTextDecoration;
    private int resolvedTextDecorationStyle = NvTables.Values.TextDecorationStyle.SOLID;
    private NvTextLines textLines;
    private NvTextLines.Span plainLineSpan;
    private NvTextLines.Span[] cachedLineSpans;
    private int[] cachedLineBounds;
    private int cachedLineCount;
    private boolean cachedLineHasBg;
    private boolean plainTextMode = true;

    public NvTextView(Context context) {
        super(context);
        setIncludeFontPadding(false);
        setPadding(0, 0, 0, 0);
        setBreakStrategy(Layout.BREAK_STRATEGY_SIMPLE);
        setHyphenationFrequency(NvViewText.HYPHENATION_FREQUENCY);
        if (Build.VERSION.SDK_INT >= 35) setUseBoundsForWidth(false);
    }

    @Override public void setPointerEventsNone(boolean none) { pointerEventsNone = none; }
    @Override public boolean isPointerEventsNone() { return pointerEventsNone; }
    @Override public void setClipShape(byte[] shapeBytes, float density) { clipHelper.set(this, shapeBytes, density); }
    @Override public void setMaskImage(io.github.nativeview.host.generated.NvMaskImageView mask) { maskHelper.set(this, mask); }
    @Override public boolean dispatchTouchEvent(MotionEvent ev) {
        return !pointerEventsNone && clipHelper.containsTouch(this, ev) && super.dispatchTouchEvent(ev);
    }
    @Override public boolean onTouchEvent(MotionEvent ev) {
        final boolean hidden = !isTextSelectable() && NvTapFocus.touched(this, ev);
        return NvTapFocus.handled(this, hidden, super.onTouchEvent(ev));
    }
    @Override public void draw(Canvas canvas) { maskHelper.draw(this, canvas, 0f, 0f, drawClipped); }

    /** {@code true} when a font settings or font-family resource of the plain text style republished. */
    boolean hasDirtyStyleSettings(SceneReader s) {
        return (lastFontFamilyRes != 0 && s.isResourceDirty(lastFontFamilyRes))
                || (variations.res != 0 && s.isResourceDirty(variations.res))
                || (features.res != 0 && s.isResourceDirty(features.res));
    }

    boolean applyTextStyleIfChanged(TextStyle st, int layoutDir, float fontScale) {
        return applyTextStyleIfChanged(st, layoutDir, fontScale, null, null);
    }

    boolean applyTextStyleIfChanged(
            TextStyle st, int layoutDir, float fontScale, SceneReader s, FrameHost surface) {
        final int argb = Rgba.toArgb(st.color);
        final float effScale = Float.isFinite(fontScale) && fontScale > 0f ? fontScale : 1f;
        final float scaledDip = st.fontSize * effScale;
        final int fsBits = Float.floatToRawIntBits(scaledDip);
        final String family;
        if (!styleInitialized || st.fontFamily != lastFontFamilyRes
                || (st.fontFamily != 0 && s != null && s.isResourceDirty(st.fontFamily))) {
            family = FontSettings.resolveTextRes(surface, st.fontFamily);
            lastFontFamilyRes = st.fontFamily;
        } else {
            family = lastFontFamily;
        }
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
        if (variations.update(st.fontVariations, false, !styleInitialized, s, surface) || typefaceChanged) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) setFontVariationSettings(variations.settings);
            layoutChanged = true;
        }
        if (features.update(st.fontFeatures, true, !styleInitialized, s, surface)) {
            setFontFeatureSettings(features.settings);
            layoutChanged = true;
        }
        if (applyParagraphLayoutIfChanged(st.align, baseDir)) {
            layoutChanged = true;
        }
        if (!styleInitialized || resolvedTextDecoration != st.textDecoration
                || resolvedTextDecorationStyle != st.textDecorationStyle) {
            resolvedTextDecoration = st.textDecoration;
            resolvedTextDecorationStyle = st.textDecorationStyle;
            final boolean solid = st.textDecorationStyle == NvTables.Values.TextDecorationStyle.SOLID;
            int flags = getPaintFlags() & ~(Paint.UNDERLINE_TEXT_FLAG | Paint.STRIKE_THRU_TEXT_FLAG);
            if (solid && (st.textDecoration & NvTables.Values.TextDecoration.UNDERLINE) != 0) {
                flags |= Paint.UNDERLINE_TEXT_FLAG;
            }
            if (solid && (st.textDecoration & NvTables.Values.TextDecoration.LINE_THROUGH) != 0) {
                flags |= Paint.STRIKE_THRU_TEXT_FLAG;
            }
            setPaintFlags(flags);
            invalidate();
        }
        styleInitialized = true;
        if (layoutChanged) clearHandedOffLayout();
        return layoutChanged;
    }

    boolean applyParagraphLayoutIfChanged(int align, int baseDir) {
        if (lastAlign == align && lastBaseDir == baseDir) return false;
        lastAlign = align;
        lastBaseDir = baseDir;
        resolvedAlign = align;
        resolvedBaseDir = baseDir;
        NvViewText.applyParagraphLayoutRaw(this, align, baseDir);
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
                && resolvedTextDecoration == 0
                && variations.settings == null
                && features.settings == null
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
        lastFontFamilyRes = 0;
        lastFontFamily = "";
        resolvedTextDecoration = 0;
        resolvedTextDecorationStyle = NvTables.Values.TextDecorationStyle.SOLID;
        setPaintFlags(getPaintFlags() & ~(Paint.UNDERLINE_TEXT_FLAG | Paint.STRIKE_THRU_TEXT_FLAG));
        variations.reset();
        features.reset();
        lastRunSettingsRes = null;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) setFontVariationSettings(null);
        setFontFeatureSettings(null);
        cachedLineSpans = null;
        cachedLineBounds = null;
        cachedLineCount = 0;
        cachedLineHasBg = false;
        clearHandedOffLayout();
    }

    /** Records the font resources (family, variations, features) painted runs use (to repaint when republished). */
    void recordRunSettingsRes(ParagraphSlabs ps, int rOff, int rLen) {
        boolean any = false;
        for (int k = 0; k < rLen && !any; k++) {
            final int idx = rOff + k;
            any = ps.runFontFamily(idx) != 0
                    || ps.runFontVariations(idx) != 0
                    || ps.runFontFeatures(idx) != 0;
        }
        if (!any) { lastRunSettingsRes = null; return; }
        final int[] ids = new int[rLen * 3];
        for (int k = 0; k < rLen; k++) {
            final int idx = rOff + k;
            ids[3 * k] = ps.runFontFamily(idx);
            ids[3 * k + 1] = ps.runFontVariations(idx);
            ids[3 * k + 2] = ps.runFontFeatures(idx);
        }
        lastRunSettingsRes = ids;
    }

    void clearRunSettingsRes() { lastRunSettingsRes = null; }

    boolean hasDirtyRunSettings(SceneReader s) {
        final int[] ids = lastRunSettingsRes;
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
        cacheLineSpans(getText());
    }

    private void cacheLineSpans(CharSequence cs) {
        cachedLineCount = 0;
        cachedLineHasBg = false;
        if (!(cs instanceof Spanned)) {
            cachedLineSpans = null;
            return;
        }
        final Spanned sp = (Spanned) cs;
        final NvTextLines.Span[] spans = sp.getSpans(0, sp.length(), NvTextLines.Span.class);
        if (spans == null || spans.length == 0) {
            cachedLineSpans = null;
            return;
        }
        cachedLineSpans = spans;
        final int needed = spans.length * 2;
        if (cachedLineBounds == null || cachedLineBounds.length < needed) cachedLineBounds = new int[needed];
        boolean hasBg = false;
        for (int i = 0; i < spans.length; i++) {
            final NvTextLines.Span span = spans[i];
            cachedLineBounds[i << 1] = sp.getSpanStart(span);
            cachedLineBounds[(i << 1) | 1] = sp.getSpanEnd(span);
            if ((span.bgArgb >>> 24) != 0) hasBg = true;
        }
        cachedLineCount = spans.length;
        cachedLineHasBg = hasBg;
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
        drawLines(canvas, true);
        super.onDraw(canvas);
        drawLines(canvas, false);
    }

    /** Underlines and overlines lie behind the glyphs (after deferred run backgrounds), strike-through over them. */
    private void drawLines(Canvas canvas, boolean behind) {
        final Layout layout = getLayout();
        if (layout == null || layout.getLineCount() == 0) return;
        if (plainTextMode) {
            final int custom = DecorationStroke.custom(resolvedTextDecoration, resolvedTextDecorationStyle, 0);
            if (custom == 0) return;
            if (plainLineSpan == null) plainLineSpan = new NvTextLines.Span();
            plainLineSpan.set(custom, resolvedTextDecorationStyle, getCurrentTextColor(),
                    Float.NaN, Float.NaN, 1f, getTextSize(), 0, 0);
            lines().draw(canvas, this, layout, 0, getText().length(), plainLineSpan, behind);
            return;
        }
        final int count = cachedLineCount;
        if (count == 0) return;
        final NvTextLines drawer = lines();
        if (behind && cachedLineHasBg) {
            for (int i = 0; i < count; i++) {
                drawer.drawBackground(canvas, this, layout, cachedLineBounds[i << 1], cachedLineBounds[(i << 1) | 1], cachedLineSpans[i]);
            }
        }
        for (int i = 0; i < count; i++) {
            drawer.draw(canvas, this, layout, cachedLineBounds[i << 1], cachedLineBounds[(i << 1) | 1], cachedLineSpans[i], behind);
        }
    }

    private NvTextLines lines() {
        if (textLines == null) textLines = new NvTextLines();
        return textLines;
    }

    /** Multi-run paragraph {@link SpannableStringBuilder} with per-run colors, backgrounds, fonts, variations, placeholders, and decorations. */
    static SpannableStringBuilder buildParagraphSpannable(
            ParagraphSlabs ps, int pSlot, int rOff, int rLen, float density, float fontScale, FrameHost surface) {
        final SpannableStringBuilder sb = new SpannableStringBuilder();
        for (int k = 0; k < rLen; k++) {
            final int idx = rOff + k;
            final int flags = ps.runFlags(idx);
            if ((flags & PlaceholderSpan.TEXT_RUN_FLAG_PLACEHOLDER) != 0) {
                final int start = sb.length();
                sb.append('\uFFFC');
                sb.setSpan(new PlaceholderSpan(ps.runFontSize(idx), ps.runLineHeight(idx), ps.runLineHeightUnit(idx), density, fontScale),
                        start, sb.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
                continue;
            }
            final String piece = ps.runText(pSlot, idx);
            if (piece.isEmpty()) continue;
            final int start = sb.length();
            sb.append(piece);
            final int end = sb.length();
            final boolean hidden = (flags & NvRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0;
            final int fg = hidden ? Color.TRANSPARENT : Rgba.toArgb(ps.runColor(idx));
            sb.setSpan(new ForegroundColorSpan(fg), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            final int bg = ps.runBackground(idx);
            final int deco = hidden ? 0 : ps.runTextDecoration(idx), decoStyle = ps.runTextDecorationStyle(idx);
            final int custom = DecorationStroke.custom(deco, decoStyle, ps.runDecorationSet(idx));
            final int decoArgb = Rgba.toArgb(ps.runDecorationColor(idx));
            final int bgArgb = (!hidden && (bg >>> 24) != 0) ? Rgba.toArgb(bg) : 0;
            final boolean ownBg = bgArgb != 0 && (custom & ~NvTables.Values.TextDecoration.LINE_THROUGH) != 0 && (decoArgb >>> 24) != 0;
            if (bgArgb != 0 && !ownBg) sb.setSpan(new BackgroundColorSpan(bgArgb), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            final RunMetricSpan metrics = new RunMetricSpan(ps.runFontSize(idx), ps.runFontWeight(idx),
                    ps.runFontStyle(idx) != NvTables.Values.FontStyle.NORMAL,
                    FontSettings.resolveTextRes(surface, ps.runFontFamily(idx)),
                    FontSettings.resolveAndroidSettings(surface, ps.runFontVariations(idx), false),
                    FontSettings.resolveAndroidSettings(surface, ps.runFontFeatures(idx), true),
                    ps.runLetterSpacing(idx), ps.runBaselineShift(idx), density, fontScale);
            sb.setSpan(metrics, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            final int system = deco & ~custom;
            if ((system & NvTables.Values.TextDecoration.UNDERLINE) != 0) sb.setSpan(new UnderlineSpan(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            if ((system & NvTables.Values.TextDecoration.LINE_THROUGH) != 0) sb.setSpan(new StrikethroughSpan(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            if (custom != 0) {
                sb.setSpan(new NvTextLines.Span(custom, decoStyle, decoArgb, ps.runDecorationThickness(idx),
                        ps.runUnderlineOffset(idx), density * fontScale, metrics.sizePx, metrics.baselineShiftPx, ownBg ? bgArgb : 0),
                        start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
        }
        return sb;
    }

    /**
     * Shared per-run typography span used by both measurement and rendered paragraph
     * {@link SpannableStringBuilder}s: size, typeface, OpenType settings, tracking and core's
     * superscript / subscript baseline shift.
     */
    public static final class RunMetricSpan extends MetricAffectingSpan {
        private final float sizePx;
        private final int weight;
        private final boolean italic;
        private final String family;
        public final String fontVariations;
        public final String fontFeatures;
        private final float letterSpacingEm;
        /** {@link TextPaint#baselineShift} pixels (positive lowers, so a raised run is negative). */
        public final int baselineShiftPx;

        RunMetricSpan(float sizeDp, int weight, boolean italic, String family, String fontVariations,
                      String fontFeatures, float letterSpacingDp, float baselineShiftDp, float density, float fontScale) {
            final float effSize = Float.isFinite(sizeDp) && sizeDp > 0f ? sizeDp : SceneSemantics.DEFAULT_FONT_SIZE;
            this.sizePx = effSize * density * fontScale;
            this.weight = weight;
            this.italic = italic;
            this.family = family != null ? family : "";
            this.fontVariations = fontVariations != null && !fontVariations.isEmpty() ? fontVariations : null;
            this.fontFeatures = fontFeatures != null && !fontFeatures.isEmpty() ? fontFeatures : null;
            this.baselineShiftPx = -Math.round(SceneSemantics.finite(baselineShiftDp, 0f) * density * fontScale);
            final float ls = SceneSemantics.finite(letterSpacingDp, 0f);
            this.letterSpacingEm = ls != 0f && effSize > 0f ? ls / effSize : 0f;
        }

        // Paint-only baseline shift: `updateMeasureState` keeps unshifted line-box height,
        // while `updateDrawState` shifts the drawn superscript/subscript glyphs.
        @Override public void updateDrawState(TextPaint tp) { apply(tp); tp.baselineShift += baselineShiftPx; }
        @Override public void updateMeasureState(TextPaint tp) { apply(tp); }

        private void apply(TextPaint tp) {
            tp.setTextSize(sizePx);
            tp.setTypeface(NvTextMeasurer.typeface(weight, italic, family));
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) tp.setFontVariationSettings(fontVariations);
            tp.setFontFeatureSettings(fontFeatures);
            if (letterSpacingEm != 0f) tp.setLetterSpacing(letterSpacingEm);
        }
    }

    /** {@code v}'s direct-buffer runs as one {@link SpannableStringBuilder} (zero parallel-array marshaling). */
    static SpannableStringBuilder buildMeasureSpannable(ParagraphView v, float density, float fontScale) {
        final SpannableStringBuilder sb = new SpannableStringBuilder();
        final int n = v.runCount();
        for (int k = 0; k < n; k++) {
            final int start = sb.length();
            if ((v.runFlags(k) & PlaceholderSpan.TEXT_RUN_FLAG_PLACEHOLDER) != 0) {
                sb.append('\uFFFC');
                sb.setSpan(new PlaceholderSpan(v.runFontSize(k), v.runLineHeight(k), v.runLineHeightUnit(k), density, fontScale),
                        start, sb.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
                continue;
            }
            final String piece = v.runText(k);
            if (piece.isEmpty()) continue;
            sb.append(piece);
            sb.setSpan(new RunMetricSpan(v.runFontSize(k), v.runFontWeight(k),
                    v.runFontStyle(k) != NvTables.Values.FontStyle.NORMAL,
                    v.runFontFamily(k), v.runVariationsCss(k), v.runFeaturesCss(k),
                    v.runLetterSpacing(k), v.runBaselineShift(k), density, fontScale),
                    start, sb.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        }
        return sb;
    }

    /** {@code p}'s text with one {@link RunMetricSpan} or {@link PlaceholderSpan} per run. */
    static SpannableStringBuilder buildMeasureSpannable(ParagraphRuns p, float density, float fontScale) {
        final SpannableStringBuilder sb = new SpannableStringBuilder(p.text);
        final int len = p.text.length();
        for (int k = 0; k < p.size(); k++) {
            final int start = Math.max(0, Math.min(p.starts[k], len));
            final int end = Math.max(start, Math.min(p.ends[k], len));
            if (end <= start) continue;
            final Object span = (p.flags[k] & PlaceholderSpan.TEXT_RUN_FLAG_PLACEHOLDER) != 0
                    ? new PlaceholderSpan(p.fontSizes[k], p.lineHeights[k], p.lineHeightUnits[k], density, fontScale)
                    : new RunMetricSpan(p.fontSizes[k], p.fontWeights[k], p.fontStyles[k] != NvTables.Values.FontStyle.NORMAL,
                            p.family(k), p.variations(k), p.features(k), p.letterSpacings[k], p.baselineShift(k),
                            density, fontScale);
            sb.setSpan(span, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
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
        return baseDirection == NvRuntimeAbi.BASE_DIR_RTL ? TextDirectionHeuristics.RTL
                : (baseDirection == NvRuntimeAbi.BASE_DIR_LTR ? TextDirectionHeuristics.LTR : TextDirectionHeuristics.FIRSTSTRONG_LTR);
    }

    static float longestWordSpanned(TextPaint paint, SpannableStringBuilder sb, int maxWrapPx) {
        float longest = 0f;
        for (int start = 0, i = 0, len = sb.length(); i <= len; i++) {
            if (i == len || Character.isWhitespace(sb.charAt(i))) {
                if (i > start) {
                    final StaticLayout l = NvViewText.configureLayoutBuilder(StaticLayout.Builder.obtain(sb, start, i, paint, maxWrapPx)).build();
                    if (l.getLineCount() > 0) longest = Math.max(longest, l.getLineWidth(0));
                }
                start = i + 1;
            }
        }
        return longest;
    }

    static float longestWord(TextPaint paint, String text) {
        float longest = 0f;
        for (int start = 0, i = 0, len = text.length(); i <= len; i++) {
            if (i == len || Character.isWhitespace(text.charAt(i))) {
                if (i > start) longest = Math.max(longest, paint.measureText(text, start, i));
                start = i + 1;
            }
        }
        return longest;
    }
}
