package io.github.nativeview.android;

import android.graphics.Paint;
import android.graphics.Typeface;
import android.os.Build;
import android.text.Layout;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.StaticLayout;
import android.text.TextDirectionHeuristic;
import android.text.TextDirectionHeuristics;
import android.text.TextPaint;
import android.text.style.MetricAffectingSpan;

import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

/**
 * Host text measurer backed by Android's text stack ({@link StaticLayout} over a {@link TextPaint}),
 * so runtime layout sizes text exactly as the {@code TextView}s that render it. Sizes are in dp
 * (logical points): the paint runs at the dp font size, and glyph metrics scale linearly.
 */
final class NvTextMeasurer implements NativeRuntime.TextMeasurer {
    /** Widest `StaticLayout` wrap width used (an int pixel width; larger means unconstrained). */
    static final float MAX_WRAP = 1 << 20;

    private final TextPaint paint = new TextPaint(Paint.ANTI_ALIAS_FLAG);

    @Override
    public void measure(String text, float fontSize, int fontWeight, float maxWidth, float[] out) {
        paint.setTextSize(Float.isFinite(fontSize) && fontSize > 0f ? fontSize : SceneSemantics.DEFAULT_FONT_SIZE);
        paint.setTypeface(typeface(fontWeight, false));
        if (text.isEmpty()) {
            out[0] = 0f;
            out[1] = (float) Math.ceil(paint.getFontMetrics(null));  // an empty line still has a line height
            return;
        }
        // max-content when unconstrained (+Inf, NaN, or wider than any layout), min-content when not
        // positive, else wrapped at the given width.
        final float wrapAt;
        if (!(maxWidth > 0f)) {
            wrapAt = Float.isNaN(maxWidth) ? paint.measureText(text) : longestWord(text);
        } else if (maxWidth >= MAX_WRAP) {
            wrapAt = paint.measureText(text);
        } else {
            wrapAt = maxWidth;
        }
        final int wrap = (int) Math.max(1f, Math.min(MAX_WRAP, (float) Math.ceil(wrapAt)));
        final StaticLayout layout = StaticLayout.Builder.obtain(text, 0, text.length(), paint, wrap)
                .setIncludePad(false)
                .build();
        float widest = 0f;
        for (int i = 0; i < layout.getLineCount(); i++) widest = Math.max(widest, layout.getLineWidth(i));
        out[0] = (float) Math.ceil(widest);
        out[1] = (float) Math.ceil(layout.getHeight());
    }

    @Override
    public void measureParagraph(
            String text,
            int[] runStarts,
            int[] runEnds,
            float[] fontSizes,
            int[] fontWeights,
            int[] fontStyles,
            String[] fontFamilies,
            float[] letterSpacings,
            float[] lineHeights,
            int[] lineHeightUnits,
            int textAlign,
            int baseDirection,
            int maxLines,
            int whiteSpace,
            int wordBreak,
            int overflowWrap,
            float maxWidth,
            float[] out) {
        if (runStarts.length == 0) {
            measure(text, SceneSemantics.DEFAULT_FONT_SIZE, SceneSemantics.DEFAULT_FONT_WEIGHT, maxWidth, out);
            return;
        }
        final float baseSize = Float.isFinite(fontSizes[0]) && fontSizes[0] > 0f ? fontSizes[0] : SceneSemantics.DEFAULT_FONT_SIZE;
        final String baseFamily = fontFamilies != null && fontFamilies.length > 0 ? fontFamilies[0] : "";
        paint.setTextSize(baseSize);
        paint.setTypeface(typeface(fontWeights[0], fontStyles[0] != NvTables.Values.FontStyle.NORMAL, baseFamily));
        if (text.isEmpty()) {
            out[0] = 0f;
            out[1] = (float) Math.ceil(paint.getFontMetrics(null));
            return;
        }
        final SpannableStringBuilder sb = buildSpannable(
                text, runStarts, runEnds, fontSizes, fontWeights, fontStyles, fontFamilies, letterSpacings);
        final boolean noWrap = whiteSpace == NvTables.Values.WhiteSpace.NO_WRAP
                || whiteSpace == NvTables.Values.WhiteSpace.PRE;
        final float wrapAt;
        if (noWrap || Float.isNaN(maxWidth) || maxWidth >= MAX_WRAP) {
            wrapAt = MAX_WRAP;
        } else if (!(maxWidth > 0f)) {
            wrapAt = longestWordSpanned(sb);
        } else {
            wrapAt = maxWidth;
        }
        final int wrap = (int) Math.max(1f, Math.min(MAX_WRAP, (float) Math.ceil(wrapAt)));
        final StaticLayout.Builder b = StaticLayout.Builder.obtain(sb, 0, sb.length(), paint, wrap)
                .setAlignment(layoutAlignment(textAlign, baseDirection))
                .setTextDirection(textDirection(baseDirection))
                .setIncludePad(false);
        if (maxLines > 0) b.setMaxLines(maxLines);
        final StaticLayout layout = b.build();
        float widest = 0f;
        for (int i = 0; i < layout.getLineCount(); i++) widest = Math.max(widest, layout.getLineWidth(i));
        out[0] = (float) Math.ceil(widest);
        out[1] = (float) Math.ceil(layout.getHeight());
    }

    @Override
    public int hitTestParagraph(
            String text,
            int[] runStarts,
            int[] runEnds,
            int[] runNodeIds,
            int[] runFlags,
            float[] fontSizes,
            int[] fontWeights,
            int[] fontStyles,
            String[] fontFamilies,
            float[] letterSpacings,
            float[] lineHeights,
            int[] lineHeightUnits,
            int textAlign,
            int baseDirection,
            int maxLines,
            int whiteSpace,
            int wordBreak,
            int overflowWrap,
            float boxWidth,
            float x,
            float y) {
        if (text.isEmpty() || runStarts.length == 0 || !Float.isFinite(x) || !Float.isFinite(y) || x < 0f || y < 0f) {
            return 0;
        }
        final float baseSize = Float.isFinite(fontSizes[0]) && fontSizes[0] > 0f ? fontSizes[0] : SceneSemantics.DEFAULT_FONT_SIZE;
        final String baseFamily = fontFamilies != null && fontFamilies.length > 0 ? fontFamilies[0] : "";
        paint.setTextSize(baseSize);
        paint.setTypeface(typeface(fontWeights[0], fontStyles[0] != NvTables.Values.FontStyle.NORMAL, baseFamily));
        final SpannableStringBuilder sb = buildSpannable(
                text, runStarts, runEnds, fontSizes, fontWeights, fontStyles, fontFamilies, letterSpacings);
        final boolean noWrap = whiteSpace == NvTables.Values.WhiteSpace.NO_WRAP
                || whiteSpace == NvTables.Values.WhiteSpace.PRE;
        final float wrapAt = (noWrap || !Float.isFinite(boxWidth) || boxWidth <= 0f || boxWidth >= MAX_WRAP)
                ? MAX_WRAP : boxWidth;
        final int wrap = (int) Math.max(1f, Math.min(MAX_WRAP, (float) Math.ceil(wrapAt)));
        final StaticLayout.Builder b = StaticLayout.Builder.obtain(sb, 0, sb.length(), paint, wrap)
                .setAlignment(layoutAlignment(textAlign, baseDirection))
                .setTextDirection(textDirection(baseDirection))
                .setIncludePad(false);
        if (maxLines > 0) b.setMaxLines(maxLines);
        final StaticLayout layout = b.build();
        if (layout.getLineCount() == 0 || y >= layout.getHeight()) return 0;
        final int line = layout.getLineForVertical((int) Math.floor(y));
        if (line < 0 || line >= layout.getLineCount()) return 0;
        if (y < layout.getLineTop(line) || y >= layout.getLineBottom(line)) return 0;
        if (x < layout.getLineLeft(line) || x >= layout.getLineRight(line)) return 0;
        int offset = layout.getOffsetForHorizontal(line, x);
        final int lineStart = layout.getLineStart(line);
        final int lineEnd = layout.getLineVisibleEnd(line);
        if (offset >= lineEnd && offset > lineStart) offset--;
        if (offset < lineStart || offset >= lineEnd) return 0;
        for (int k = 0; k < runStarts.length; k++) {
            if (offset >= runStarts[k] && offset < runEnds[k]) {
                return (runFlags[k] & NvRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0 ? 0 : runNodeIds[k];
            }
        }
        return 0;
    }

    private static SpannableStringBuilder buildSpannable(
            String text,
            int[] runStarts,
            int[] runEnds,
            float[] fontSizes,
            int[] fontWeights,
            int[] fontStyles,
            String[] fontFamilies,
            float[] letterSpacings) {
        final SpannableStringBuilder sb = new SpannableStringBuilder(text);
        final int len = text.length();
        for (int k = 0; k < runStarts.length; k++) {
            final int start = Math.max(0, Math.min(runStarts[k], len));
            final int end = Math.max(start, Math.min(runEnds[k], len));
            if (end <= start) continue;
            final float size = Float.isFinite(fontSizes[k]) && fontSizes[k] > 0f
                    ? fontSizes[k] : SceneSemantics.DEFAULT_FONT_SIZE;
            final int weight = fontWeights[k];
            final boolean italic = fontStyles[k] != NvTables.Values.FontStyle.NORMAL;
            final String family = fontFamilies != null && k < fontFamilies.length ? fontFamilies[k] : "";
            final float ls = SceneSemantics.finite(letterSpacings[k], 0f);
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
                    tp.setTextSize(size);
                    tp.setTypeface(typeface(weight, italic, family));
                    if (ls != 0f && size > 0f) tp.setLetterSpacing(ls / size);
                }
            }, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        }
        return sb;
    }

    static Layout.Alignment layoutAlignment(int textAlign, int baseDirection) {
        final boolean rtl = baseDirection == NvRuntimeAbi.BASE_DIR_RTL;
        switch (textAlign) {
            case NvTables.Values.TextAlign.CENTER:
                return Layout.Alignment.ALIGN_CENTER;
            case NvTables.Values.TextAlign.END:
                return Layout.Alignment.ALIGN_OPPOSITE;
            case NvTables.Values.TextAlign.LEFT:
                return rtl ? Layout.Alignment.ALIGN_OPPOSITE : Layout.Alignment.ALIGN_NORMAL;
            case NvTables.Values.TextAlign.RIGHT:
                return rtl ? Layout.Alignment.ALIGN_NORMAL : Layout.Alignment.ALIGN_OPPOSITE;
            default:
                return Layout.Alignment.ALIGN_NORMAL;
        }
    }

    static TextDirectionHeuristic textDirection(int baseDirection) {
        if (baseDirection == NvRuntimeAbi.BASE_DIR_RTL) return TextDirectionHeuristics.RTL;
        if (baseDirection == NvRuntimeAbi.BASE_DIR_LTR) return TextDirectionHeuristics.LTR;
        return TextDirectionHeuristics.FIRSTSTRONG_LTR;
    }

    private float longestWordSpanned(SpannableStringBuilder sb) {
        float longest = 0f;
        int start = 0;
        final int len = sb.length();
        for (int i = 0; i <= len; i++) {
            if (i == len || Character.isWhitespace(sb.charAt(i))) {
                if (i > start) {
                    final StaticLayout l = StaticLayout.Builder.obtain(sb, start, i, paint, (int) MAX_WRAP)
                            .setIncludePad(false)
                            .build();
                    if (l.getLineCount() > 0) longest = Math.max(longest, l.getLineWidth(0));
                }
                start = i + 1;
            }
        }
        return longest;
    }

    private float longestWord(String text) {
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

    /** CSS weight ({@code 100..900}) and italic as an Android typeface. */
    static Typeface typeface(int weight, boolean italic) {
        return typeface(weight, italic, null);
    }

    /** CSS {@code font-family} list, weight ({@code 100..900}), and italic as an Android typeface. */
    static Typeface typeface(int weight, boolean italic, String fontFamily) {
        final Typeface base = baseTypeface(fontFamily);
        if (Build.VERSION.SDK_INT >= 28) {
            return Typeface.create(base, Math.max(1, Math.min(1000, weight)), italic);
        }
        final int style = (weight >= 600 ? Typeface.BOLD : Typeface.NORMAL) | (italic ? Typeface.ITALIC : 0);
        return Typeface.create(base, style);
    }

    static Typeface baseTypeface(String fontFamily) {
        if (fontFamily == null || fontFamily.isEmpty()) return Typeface.DEFAULT;
        int pos = 0;
        final int len = fontFamily.length();
        while (pos < len) {
            int comma = fontFamily.indexOf(',', pos);
            if (comma < 0) comma = len;
            String token = fontFamily.substring(pos, comma).trim();
            pos = comma + 1;
            if (token.length() >= 2 && ((token.startsWith("\"") && token.endsWith("\""))
                    || (token.startsWith("'") && token.endsWith("'")))) {
                token = token.substring(1, token.length() - 1).trim();
            }
            if (token.isEmpty()) continue;
            switch (token.toLowerCase(java.util.Locale.ROOT)) {
                case "monospace":
                case "ui-monospace":
                    return Typeface.MONOSPACE;
                case "serif":
                case "ui-serif":
                    return Typeface.SERIF;
                case "sans-serif":
                case "ui-sans-serif":
                    return Typeface.SANS_SERIF;
                case "system-ui":
                    return Typeface.DEFAULT;
                default: {
                    final Typeface created = Typeface.create(token, Typeface.NORMAL);
                    if (created != null && !Typeface.DEFAULT.equals(created)) {
                        return created;
                    }
                    break;
                }
            }
        }
        return Typeface.DEFAULT;
    }
}
