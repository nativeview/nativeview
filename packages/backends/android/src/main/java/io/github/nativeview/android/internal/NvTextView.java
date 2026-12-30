package io.github.nativeview.android.internal;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.DashPathEffect;
import android.graphics.Paint;
import android.graphics.Path;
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
    private Paint decoPaint;
    private Path decoPath;
    private DashPathEffect decoDotEffect, decoDashEffect;
    private float decoEffectThick = -1f;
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
        drawStyledDecorations(canvas);
    }

    private void drawStyledDecorations(Canvas canvas) {
        final Layout layout = getLayout();
        if (layout == null || layout.getLineCount() == 0) return;
        final CharSequence cs = getText();
        final boolean hasStyledPlain = plainTextMode && resolvedTextDecoration != 0
                && (resolvedTextDecorationStyle != NvTables.Values.TextDecorationStyle.SOLID
                    || (resolvedTextDecoration & NvTables.Values.TextDecoration.OVERLINE) != 0);
        if (hasStyledPlain) {
            final float thick = Math.max(1f, getTextSize() / 14f);
            for (int line = 0; line < layout.getLineCount(); line++) {
                final float x0 = layout.getLineLeft(line) + getTotalPaddingLeft();
                final float x1 = layout.getLineRight(line) + getTotalPaddingLeft();
                if (x1 <= x0) continue;
                drawLineDecoration(canvas, layout, line, x0, x1, resolvedTextDecoration, resolvedTextDecorationStyle,
                        getCurrentTextColor(), thick);
            }
            return;
        }
        if (!(cs instanceof Spanned)) return;
        final Spanned sp = (Spanned) cs;
        final StyledDecorationSpan[] spans = sp.getSpans(0, sp.length(), StyledDecorationSpan.class);
        if (spans == null || spans.length == 0) return;
        final float thick = Math.max(1f, getTextSize() / 14f);
        for (StyledDecorationSpan span : spans) {
            final int s = sp.getSpanStart(span), e = sp.getSpanEnd(span);
            if (s < 0 || e <= s) continue;
            final int firstLine = layout.getLineForOffset(s), lastLine = layout.getLineForOffset(e - 1);
            for (int line = firstLine; line <= lastLine; line++) {
                final float x0 = (line == firstLine ? layout.getPrimaryHorizontal(s) : layout.getLineLeft(line))
                        + getTotalPaddingLeft();
                final float x1 = (line == lastLine ? layout.getPrimaryHorizontal(e) : layout.getLineRight(line))
                        + getTotalPaddingLeft();
                final float lo = Math.min(x0, x1), hi = Math.max(x0, x1);
                if (hi <= lo) continue;
                drawLineDecoration(canvas, layout, line, lo, hi, span.decoration, span.style, span.colorArgb, thick);
            }
        }
    }

    private void drawLineDecoration(
            Canvas canvas, Layout layout, int line, float x0, float x1, int deco, int style, int argb, float thick) {
        if (decoPaint == null) {
            decoPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
            decoPaint.setStyle(Paint.Style.STROKE);
        }
        decoPaint.setColor(argb);
        decoPaint.setStrokeWidth(thick);
        final float base = layout.getLineBaseline(line) + getTotalPaddingTop();
        final float top = layout.getLineTop(line) + getTotalPaddingTop();
        final float bot = layout.getLineBottom(line) + getTotalPaddingTop();
        final boolean solid = style == NvTables.Values.TextDecorationStyle.SOLID;
        if (!solid && (deco & NvTables.Values.TextDecoration.UNDERLINE) != 0) {
            strokeDecoratedRule(canvas, x0, x1, Math.min(bot - thick, base + thick * 1.6f), style, thick);
        }
        if ((deco & NvTables.Values.TextDecoration.OVERLINE) != 0) {
            strokeDecoratedRule(canvas, x0, x1, top + thick * 0.8f, style, thick);
        }
        if (!solid && (deco & NvTables.Values.TextDecoration.LINE_THROUGH) != 0) {
            strokeDecoratedRule(canvas, x0, x1, (top + base) * 0.55f, style, thick);
        }
    }

    private void strokeDecoratedRule(Canvas canvas, float x0, float x1, float y, int style, float thick) {
        decoPaint.setPathEffect(null);
        switch (style) {
            case NvTables.Values.TextDecorationStyle.DOUBLE: {
                final float off = Math.max(1.5f, thick * 1.4f) * 0.5f;
                canvas.drawLine(x0, y - off, x1, y - off, decoPaint);
                canvas.drawLine(x0, y + off, x1, y + off, decoPaint);
                break;
            }
            case NvTables.Values.TextDecorationStyle.DOTTED:
                if (decoEffectThick != thick || decoDotEffect == null) {
                    decoDotEffect = new DashPathEffect(new float[]{thick, thick * 1.6f}, 0f);
                    decoDashEffect = new DashPathEffect(new float[]{thick * 4f, thick * 2f}, 0f);
                    decoEffectThick = thick;
                }
                decoPaint.setPathEffect(decoDotEffect);
                canvas.drawLine(x0, y, x1, y, decoPaint);
                break;
            case NvTables.Values.TextDecorationStyle.DASHED:
                if (decoEffectThick != thick || decoDashEffect == null) {
                    decoDotEffect = new DashPathEffect(new float[]{thick, thick * 1.6f}, 0f);
                    decoDashEffect = new DashPathEffect(new float[]{thick * 4f, thick * 2f}, 0f);
                    decoEffectThick = thick;
                }
                decoPaint.setPathEffect(decoDashEffect);
                canvas.drawLine(x0, y, x1, y, decoPaint);
                break;
            case NvTables.Values.TextDecorationStyle.WAVY: {
                if (decoPath == null) decoPath = new Path();
                decoPath.rewind();
                final float amp = Math.max(1.5f, thick * 1.25f), half = Math.max(3f, thick * 2.5f);
                decoPath.moveTo(x0, y);
                float x = x0, sign = 1f;
                while (x < x1) {
                    final float next = Math.min(x + half, x1);
                    decoPath.quadTo((x + next) * 0.5f, y + sign * amp, next, y);
                    x = next;
                    sign = -sign;
                }
                canvas.drawPath(decoPath, decoPaint);
                break;
            }
            default:
                canvas.drawLine(x0, y, x1, y, decoPaint);
                break;
        }
    }

    static final class StyledDecorationSpan {
        final int decoration, style, colorArgb;
        StyledDecorationSpan(int decoration, int style, int colorArgb) {
            this.decoration = decoration; this.style = style; this.colorArgb = colorArgb;
        }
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
            if (!hidden && (bg >>> 24) != 0) sb.setSpan(new BackgroundColorSpan(Rgba.toArgb(bg)), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            sb.setSpan(new RunMetricSpan(ps.runFontSize(idx), ps.runFontWeight(idx),
                    ps.runFontStyle(idx) != NvTables.Values.FontStyle.NORMAL,
                    FontSettings.resolveTextRes(surface, ps.runFontFamily(idx)),
                    FontSettings.resolveAndroidSettings(surface, ps.runFontVariations(idx), false),
                    FontSettings.resolveAndroidSettings(surface, ps.runFontFeatures(idx), true),
                    ps.runLetterSpacing(idx), ps.runBaselineShift(idx), density, fontScale),
                    start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            final int deco = ps.runTextDecoration(idx), decoStyle = ps.runTextDecorationStyle(idx);
            final boolean solidDeco = decoStyle == NvTables.Values.TextDecorationStyle.SOLID;
            if (solidDeco && (deco & NvTables.Values.TextDecoration.UNDERLINE) != 0) sb.setSpan(new UnderlineSpan(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            if (solidDeco && (deco & NvTables.Values.TextDecoration.LINE_THROUGH) != 0) sb.setSpan(new StrikethroughSpan(), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            if (deco != 0 && (!solidDeco || (deco & NvTables.Values.TextDecoration.OVERLINE) != 0)) sb.setSpan(new StyledDecorationSpan(deco, decoStyle, fg), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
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
