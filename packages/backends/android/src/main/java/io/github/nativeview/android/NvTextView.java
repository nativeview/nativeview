package io.github.nativeview.android;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.StaticLayout;
import android.text.TextPaint;
import android.text.style.BackgroundColorSpan;
import android.text.style.ForegroundColorSpan;
import android.text.style.MetricAffectingSpan;
import android.text.style.StrikethroughSpan;
import android.text.style.UnderlineSpan;
import android.util.TypedValue;
import android.widget.TextView;

import io.github.nativeview.host.ParagraphSlabs;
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
final class NvTextView extends TextView {
    private StaticLayout handedOffLayout;
    private int handedOffEpoch = -1;
    private int handedOffWidthPx = -1;
    int directDrawCount;

    private boolean styleInitialized;
    private int lastColorArgb;
    private int lastFontSizeBits;
    private int lastFontWeight;
    private boolean lastItalic;
    private String lastFontFamily = "";
    private int lastLetterSpacingBits;
    private int lastAlign = Integer.MIN_VALUE;
    private int lastBaseDir = Integer.MIN_VALUE;
    private int lastMaxLines = Integer.MIN_VALUE;
    private float resolvedFontSizeDp;
    private int resolvedFontWeight = 400;
    private boolean resolvedItalic;
    private String resolvedFontFamily = "";
    private float resolvedLetterSpacing;
    private int resolvedAlign = NvTables.Values.TextAlign.START;
    private int resolvedBaseDir = NvRuntimeAbi.BASE_DIR_LTR;
    private boolean plainTextMode = true;

    NvTextView(Context context) {
        super(context);
        setIncludeFontPadding(false);
        setPadding(0, 0, 0, 0);
    }

    boolean applyTextStyleIfChanged(TextStyle st, int layoutDir) {
        final int argb = Rgba.toArgb(st.color);
        final int fsBits = Float.floatToRawIntBits(st.fontSize);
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
            setTextSize(TypedValue.COMPLEX_UNIT_DIP, st.fontSize);
            lastFontSizeBits = fsBits;
            resolvedFontSizeDp = st.fontSize;
            layoutChanged = true;
        }
        if (!styleInitialized || lastFontWeight != st.fontWeight || lastItalic != st.italic
                || !lastFontFamily.equals(family)) {
            setTypeface(NvTextMeasurer.typeface(st.fontWeight, st.italic, family));
            lastFontWeight = st.fontWeight;
            lastItalic = st.italic;
            lastFontFamily = family;
            resolvedFontWeight = st.fontWeight;
            resolvedItalic = st.italic;
            resolvedFontFamily = family;
            layoutChanged = true;
        }
        if (!styleInitialized || lastLetterSpacingBits != lsBits) {
            setLetterSpacing(ls);
            lastLetterSpacingBits = lsBits;
            resolvedLetterSpacing = st.letterSpacing;
            layoutChanged = true;
        }
        if (applyParagraphLayoutIfChanged(st.align, baseDir)) {
            layoutChanged = true;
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
        NvViewStyle.applyParagraphLayoutRaw(this, align, baseDir);
        clearHandedOffLayout();
        return true;
    }

    void applyMaxLinesIfChanged(int maxLines) {
        final int clamped = maxLines > 0 ? maxLines : Integer.MAX_VALUE;
        if (lastMaxLines == clamped) return;
        lastMaxLines = clamped;
        setMaxLines(clamped);
        clearHandedOffLayout();
    }

    void setPlainTextMode(boolean plain) {
        if (plainTextMode != plain) {
            plainTextMode = plain;
            clearHandedOffLayout();
        }
    }

    void bindHandoffFrom(NvTextMeasurer measurer, int widthPx) {
        if (measurer == null || isTextSelectable() || !plainTextMode || widthPx <= 0) {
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
        final StaticLayout hit = measurer.findPlainHandoff(
                cs.toString(), resolvedFontSizeDp, resolvedFontWeight, resolvedItalic,
                resolvedFontFamily, resolvedLetterSpacing, resolvedAlign, resolvedBaseDir, widthPx);
        handedOffLayout = hit;
        handedOffEpoch = hit != null ? epoch : -1;
        handedOffWidthPx = hit != null ? widthPx : -1;
    }

    void setHandedOffLayout(StaticLayout layout, int epoch, int widthPx) {
        handedOffLayout = layout;
        handedOffEpoch = layout != null ? epoch : -1;
        handedOffWidthPx = layout != null ? widthPx : -1;
    }

    void clearHandedOffLayout() {
        handedOffLayout = null;
        handedOffEpoch = -1;
        handedOffWidthPx = -1;
    }

    void resetStyleCache() {
        styleInitialized = false;
        lastAlign = Integer.MIN_VALUE;
        lastBaseDir = Integer.MIN_VALUE;
        lastMaxLines = Integer.MIN_VALUE;
        clearHandedOffLayout();
    }

    boolean hasHandedOffLayout() {
        return handedOffLayout != null;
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
        if (!isTextSelectable() && handedOffLayout != null
                && MeasureSpec.getMode(widthMeasureSpec) == MeasureSpec.EXACTLY
                && MeasureSpec.getMode(heightMeasureSpec) == MeasureSpec.EXACTLY) {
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
        if (!isTextSelectable() && layout != null) {
            layout.getPaint().setColor(getCurrentTextColor());
            final int saved = canvas.save();
            canvas.translate(getPaddingLeft(), getPaddingTop());
            layout.draw(canvas);
            canvas.restoreToCount(saved);
            directDrawCount++;
            return;
        }
        super.onDraw(canvas);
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
            final boolean hidden = (ps.runFlags(idx) & NvRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0;
            final int fg = hidden ? Color.TRANSPARENT : Rgba.toArgb(ps.runColor(idx));
            sb.setSpan(new ForegroundColorSpan(fg), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            final int bg = ps.runBackground(idx);
            if (!hidden && (bg >>> 24) != 0) {
                sb.setSpan(new BackgroundColorSpan(Rgba.toArgb(bg)), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
            }
            final float rawSize = ps.runFontSize(idx);
            final float sizePx = (Float.isFinite(rawSize) && rawSize > 0f ? rawSize : SceneSemantics.DEFAULT_FONT_SIZE) * density;
            final int weight = ps.runFontWeight(idx);
            final boolean italic = ps.runFontStyle(idx) != NvTables.Values.FontStyle.NORMAL;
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
                    tp.setTypeface(NvTextMeasurer.typeface(weight, italic, family));
                    if (ls != 0f && sizePx > 0f) tp.setLetterSpacing((ls * density) / sizePx);
                }
            }, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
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
}
