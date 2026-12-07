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
import android.util.LruCache;

import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.util.Arrays;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Thread-safe host text measurer backed by Android's text stack ({@link StaticLayout} over a
 * {@link TextPaint}), so runtime layout sizes text identically to the views that render it.
 *
 * <p>Safe to invoke off the main thread: uses a per-thread scratch {@link TextPaint} and caches
 * immutable {@link StaticLayout} snapshots in bounded synchronized {@link LruCache}s for direct
 * handoff to {@link NvTextView} first draw without duplicating {@link StaticLayout.Builder} work.
 */
final class NvTextMeasurer implements NativeRuntime.TextMeasurer {
    /** Widest `StaticLayout` wrap width used (an int pixel width; larger means unconstrained). */
    static final float MAX_WRAP = 1 << 20;
    private static final int MEASURE_CACHE_MAX_ENTRIES = 1024;
    private static final int PARAGRAPH_CACHE_MAX_ENTRIES = 256;
    private static final int TYPEFACE_CACHE_MAX_ENTRIES = 256;

    /** Exact canonical float-bit key for plain text measurement & handoff cache. */
    private static final class MeasureKey {
        final String text;
        final int fontSizeBits;
        final int fontWeight;
        final int maxWidthBits;
        final int densityBits;
        final int hash;

        MeasureKey(String text, int fontSizeBits, int fontWeight, int maxWidthBits, int densityBits) {
            this.text = text;
            this.fontSizeBits = fontSizeBits;
            this.fontWeight = fontWeight;
            this.maxWidthBits = maxWidthBits;
            this.densityBits = densityBits;
            int h = text.hashCode();
            h = 31 * h + fontSizeBits;
            h = 31 * h + fontWeight;
            h = 31 * h + maxWidthBits;
            h = 31 * h + densityBits;
            this.hash = h;
        }

        @Override public int hashCode() { return hash; }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof MeasureKey)) return false;
            final MeasureKey k = (MeasureKey) o;
            return hash == k.hash
                    && fontSizeBits == k.fontSizeBits
                    && fontWeight == k.fontWeight
                    && maxWidthBits == k.maxWidthBits
                    && densityBits == k.densityBits
                    && text.equals(k.text);
        }
    }

    /** Cached measurement metrics paired with the immutable pixel-space {@link StaticLayout}. */
    static final class MeasureEntry {
        final float widthDp;
        final float heightDp;
        final StaticLayout layout;
        final int wrapPx;

        MeasureEntry(float widthDp, float heightDp, StaticLayout layout, int wrapPx) {
            this.widthDp = widthDp;
            this.heightDp = heightDp;
            this.layout = layout;
            this.wrapPx = wrapPx;
        }
    }

    private static final class ParagraphKey {
        final String text;
        final int[] runStarts, runEnds, fontWeights, fontStyles;
        final int[] fontSizeBits, letterSpacingBits;
        final String[] fontFamilies;
        final int textAlign, baseDirection, maxLines, wrapPx, densityBits, hash;

        ParagraphKey(
                String text, int[] runStarts, int[] runEnds, float[] fontSizes, int[] fontWeights,
                int[] fontStyles, String[] fontFamilies, float[] letterSpacings,
                int textAlign, int baseDirection, int maxLines, int wrapPx, int densityBits) {
            this.text = text;
            this.runStarts = runStarts.clone();
            this.runEnds = runEnds.clone();
            this.fontWeights = fontWeights.clone();
            this.fontStyles = fontStyles.clone();
            this.fontFamilies = fontFamilies != null ? fontFamilies.clone() : new String[0];
            this.fontSizeBits = new int[fontSizes.length];
            for (int i = 0; i < fontSizes.length; i++) this.fontSizeBits[i] = canonicalFloatBits(fontSizes[i]);
            this.letterSpacingBits = new int[letterSpacings.length];
            for (int i = 0; i < letterSpacings.length; i++) this.letterSpacingBits[i] = canonicalFloatBits(letterSpacings[i]);
            this.textAlign = textAlign;
            this.baseDirection = baseDirection;
            this.maxLines = maxLines;
            this.wrapPx = wrapPx;
            this.densityBits = densityBits;
            int h = text.hashCode();
            h = 31 * h + Arrays.hashCode(this.runStarts);
            h = 31 * h + Arrays.hashCode(this.runEnds);
            h = 31 * h + Arrays.hashCode(this.fontSizeBits);
            h = 31 * h + Arrays.hashCode(this.fontWeights);
            h = 31 * h + Arrays.hashCode(this.fontStyles);
            h = 31 * h + Arrays.hashCode(this.fontFamilies);
            h = 31 * h + Arrays.hashCode(this.letterSpacingBits);
            h = 31 * h + textAlign;
            h = 31 * h + baseDirection;
            h = 31 * h + maxLines;
            h = 31 * h + wrapPx;
            h = 31 * h + densityBits;
            this.hash = h;
        }

        @Override public int hashCode() { return hash; }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof ParagraphKey)) return false;
            final ParagraphKey k = (ParagraphKey) o;
            return hash == k.hash && textAlign == k.textAlign && baseDirection == k.baseDirection
                    && maxLines == k.maxLines && wrapPx == k.wrapPx && densityBits == k.densityBits
                    && text.equals(k.text)
                    && Arrays.equals(runStarts, k.runStarts) && Arrays.equals(runEnds, k.runEnds)
                    && Arrays.equals(fontSizeBits, k.fontSizeBits) && Arrays.equals(fontWeights, k.fontWeights)
                    && Arrays.equals(fontStyles, k.fontStyles) && Arrays.equals(fontFamilies, k.fontFamilies)
                    && Arrays.equals(letterSpacingBits, k.letterSpacingBits);
        }
    }

    private static int canonicalFloatBits(float v) {
        if (Float.isNaN(v)) return 0x7fc00000;
        if (v == 0f) return 0;
        return Float.floatToRawIntBits(v);
    }

    private static final LruCache<String, Typeface> TYPEFACE_CACHE =
            new LruCache<>(TYPEFACE_CACHE_MAX_ENTRIES);
    private static final ThreadLocal<TextPaint> THREAD_PAINT =
            ThreadLocal.withInitial(() -> new TextPaint(Paint.ANTI_ALIAS_FLAG));

    private final LruCache<MeasureKey, MeasureEntry> measureCache =
            new LruCache<>(MEASURE_CACHE_MAX_ENTRIES);
    private final LruCache<ParagraphKey, MeasureEntry> paragraphCache =
            new LruCache<>(PARAGRAPH_CACHE_MAX_ENTRIES);
    private final AtomicInteger cacheEpoch = new AtomicInteger(1);
    private volatile float density = 1f;
    private volatile float fontScale = 1f;
    int measureCacheHits;
    int measureCacheMisses;
    int paragraphCacheHits;
    int paragraphCacheMisses;
    int handoffHits;

    void setDensity(float nextDensity) {
        if (!Float.isFinite(nextDensity) || nextDensity <= 0f || Math.abs(nextDensity - density) <= 1e-4f) return;
        density = nextDensity;
        clearCache();
    }

    void setFontScale(float nextFontScale) {
        if (!Float.isFinite(nextFontScale) || nextFontScale <= 0f || Math.abs(nextFontScale - fontScale) <= 1e-4f) return;
        fontScale = nextFontScale;
        clearCache();
    }

    float density() { return density; }
    float fontScale() { return fontScale; }
    int cacheEpoch() { return cacheEpoch.get(); }
    int measureCacheSize() { return measureCache.size(); }
    int paragraphCacheSize() { return paragraphCache.size(); }

    void clearCache() {
        measureCache.evictAll();
        paragraphCache.evictAll();
        cacheEpoch.incrementAndGet();
    }

    static void clearTypefaceCache() {
        TYPEFACE_CACHE.evictAll();
    }

    @Override
    public void measure(String text, float fontSize, int fontWeight, float maxWidth, float[] out) {
        measureInternal(text, fontSize, fontWeight, maxWidth, out, true);
    }

    /**
     * Measures sensitive / password text without reading from or inserting into any shared
     * measurement or {@link StaticLayout} handoff cache.
     */
    void measureSensitive(String text, float fontSize, int fontWeight, float maxWidth, float[] out) {
        measureInternal(text, fontSize, fontWeight, maxWidth, out, false);
    }

    private void measureInternal(
            String text, float fontSize, int fontWeight, float maxWidth, float[] out, boolean allowCache) {
        final float effSize = Float.isFinite(fontSize) && fontSize > 0f ? fontSize : SceneSemantics.DEFAULT_FONT_SIZE;
        final float d = density;
        final TextPaint paint = THREAD_PAINT.get();
        if (text.isEmpty()) {
            paint.setTextSize(effSize * d);
            paint.setTypeface(typeface(fontWeight, false));
            out[0] = 0f;
            out[1] = (float) Math.ceil(paint.getFontMetrics(null) / d);
            return;
        }
        final boolean cacheable = allowCache && text.length() <= 512;
        final float normMaxWidth = Float.isNaN(maxWidth)
                ? Float.NaN
                : (maxWidth >= MAX_WRAP ? MAX_WRAP : (maxWidth <= 0f ? 0f : maxWidth));
        final MeasureKey key;
        if (cacheable) {
            key = new MeasureKey(
                    text, canonicalFloatBits(effSize), fontWeight,
                    canonicalFloatBits(normMaxWidth), canonicalFloatBits(d));
            final MeasureEntry hit = measureCache.get(key);
            if (hit != null) {
                measureCacheHits++;
                out[0] = hit.widthDp;
                out[1] = hit.heightDp;
                return;
            }
            measureCacheMisses++;
        } else {
            key = null;
        }
        paint.setTextSize(effSize * d);
        paint.setTypeface(typeface(fontWeight, false));
        final boolean isMin = !Float.isNaN(maxWidth) && !(maxWidth > 0f);
        final float wrapAtPx;
        if (isMin) {
            wrapAtPx = longestWord(paint, text);
        } else if (Float.isNaN(maxWidth) || maxWidth >= MAX_WRAP) {
            wrapAtPx = paint.measureText(text);
        } else {
            wrapAtPx = maxWidth * d;
        }
        final int wrapPx = (int) Math.max(1f, Math.min(MAX_WRAP, (float) Math.ceil(wrapAtPx)));
        final TextPaint layoutPaint = (key != null && !isMin) ? new TextPaint(paint) : paint;
        final StaticLayout layout = StaticLayout.Builder.obtain(text, 0, text.length(), layoutPaint, wrapPx)
                .setIncludePad(false)
                .build();
        float widestPx = 0f;
        for (int i = 0; i < layout.getLineCount(); i++) widestPx = Math.max(widestPx, layout.getLineWidth(i));
        out[0] = (float) Math.ceil(widestPx / d);
        out[1] = (float) Math.ceil(layout.getHeight() / d);
        if (key != null) {
            measureCache.put(key, new MeasureEntry(out[0], out[1], isMin ? null : layout, wrapPx));
        }
    }

    /** Looks up a handed-off pixel-space {@link StaticLayout} for plain single-style text. */
    StaticLayout findPlainHandoff(
            String text, float fontSize, int fontWeight, boolean italic, String fontFamily,
            float letterSpacing, int align, int baseDir, int widthPx) {
        if (text == null || text.isEmpty() || text.length() > 512 || widthPx <= 0) return null;
        if (italic || (fontFamily != null && !fontFamily.isEmpty()) || letterSpacing != 0f) return null;
        if (baseDir == NvRuntimeAbi.BASE_DIR_RTL) return null;
        if (align != NvTables.Values.TextAlign.START && align != NvTables.Values.TextAlign.LEFT) return null;
        final float effSize = Float.isFinite(fontSize) && fontSize > 0f ? fontSize : SceneSemantics.DEFAULT_FONT_SIZE;
        final float d = density;
        final int fsBits = canonicalFloatBits(effSize);
        final int dBits = canonicalFloatBits(d);
        final MeasureEntry exact = measureCache.get(
                new MeasureKey(text, fsBits, fontWeight, canonicalFloatBits(widthPx / d), dBits));
        if (exact != null && exact.layout != null) {
            handoffHits++;
            return exact.layout;
        }
        final MeasureEntry unbdd = measureCache.get(
                new MeasureKey(text, fsBits, fontWeight, canonicalFloatBits(MAX_WRAP), dBits));
        if (unbdd != null && unbdd.layout != null && unbdd.layout.getLineCount() <= 1
                && Math.ceil(unbdd.widthDp * d) <= widthPx + 1) {
            handoffHits++;
            return unbdd.layout;
        }
        final MeasureEntry nanEntry = measureCache.get(
                new MeasureKey(text, fsBits, fontWeight, canonicalFloatBits(Float.NaN), dBits));
        if (nanEntry != null && nanEntry.layout != null && nanEntry.layout.getLineCount() <= 1
                && Math.ceil(nanEntry.widthDp * d) <= widthPx + 1) {
            handoffHits++;
            return nanEntry.layout;
        }
        return null;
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
        final float d = density;
        final float baseSize = Float.isFinite(fontSizes[0]) && fontSizes[0] > 0f ? fontSizes[0] : SceneSemantics.DEFAULT_FONT_SIZE;
        final String baseFamily = fontFamilies != null && fontFamilies.length > 0 ? fontFamilies[0] : "";
        final TextPaint paint = THREAD_PAINT.get();
        paint.setTextSize(baseSize * d);
        paint.setTypeface(typeface(fontWeights[0], fontStyles[0] != NvTables.Values.FontStyle.NORMAL, baseFamily));
        if (text.isEmpty()) {
            out[0] = 0f;
            out[1] = (float) Math.ceil(paint.getFontMetrics(null) / d);
            return;
        }
        final boolean noWrap = whiteSpace == NvTables.Values.WhiteSpace.NO_WRAP
                || whiteSpace == NvTables.Values.WhiteSpace.PRE;
        final boolean isMin = !noWrap && !Float.isNaN(maxWidth) && !(maxWidth > 0f);
        final int wrapPx;
        SpannableStringBuilder sb = null;
        if (noWrap || Float.isNaN(maxWidth) || maxWidth >= MAX_WRAP) {
            wrapPx = (int) MAX_WRAP;
        } else if (isMin) {
            sb = buildSpannable(text, runStarts, runEnds, fontSizes, fontWeights, fontStyles, fontFamilies, letterSpacings, d);
            wrapPx = (int) Math.max(1f, Math.min(MAX_WRAP, (float) Math.ceil(longestWordSpanned(paint, sb))));
        } else {
            wrapPx = (int) Math.max(1f, Math.min(MAX_WRAP, (float) Math.ceil(maxWidth * d)));
        }
        final ParagraphKey pKey = !isMin && text.length() <= 1024
                ? new ParagraphKey(text, runStarts, runEnds, fontSizes, fontWeights, fontStyles,
                        fontFamilies, letterSpacings, textAlign, baseDirection, maxLines, wrapPx, canonicalFloatBits(d))
                : null;
        if (pKey != null) {
            final MeasureEntry hit = paragraphCache.get(pKey);
            if (hit != null) {
                paragraphCacheHits++;
                out[0] = hit.widthDp;
                out[1] = hit.heightDp;
                return;
            }
            paragraphCacheMisses++;
        }
        if (sb == null) {
            sb = buildSpannable(text, runStarts, runEnds, fontSizes, fontWeights, fontStyles, fontFamilies, letterSpacings, d);
        }
        final TextPaint layoutPaint = pKey != null ? new TextPaint(paint) : paint;
        final StaticLayout.Builder b = StaticLayout.Builder.obtain(sb, 0, sb.length(), layoutPaint, wrapPx)
                .setAlignment(layoutAlignment(textAlign, baseDirection))
                .setTextDirection(textDirection(baseDirection))
                .setIncludePad(false);
        if (maxLines > 0) b.setMaxLines(maxLines);
        final StaticLayout layout = b.build();
        float widestPx = 0f;
        for (int i = 0; i < layout.getLineCount(); i++) widestPx = Math.max(widestPx, layout.getLineWidth(i));
        out[0] = (float) Math.ceil(widestPx / d);
        out[1] = (float) Math.ceil(layout.getHeight() / d);
        if (pKey != null) paragraphCache.put(pKey, new MeasureEntry(out[0], out[1], layout, wrapPx));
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
        final float d = density;
        final boolean noWrap = whiteSpace == NvTables.Values.WhiteSpace.NO_WRAP
                || whiteSpace == NvTables.Values.WhiteSpace.PRE;
        final float wrapAtPx = (noWrap || !Float.isFinite(boxWidth) || boxWidth <= 0f || boxWidth >= MAX_WRAP)
                ? MAX_WRAP : boxWidth * d;
        final int wrapPx = (int) Math.max(1f, Math.min(MAX_WRAP, (float) Math.ceil(wrapAtPx)));
        StaticLayout layout = null;
        final ParagraphKey pKey = text.length() <= 1024
                ? new ParagraphKey(text, runStarts, runEnds, fontSizes, fontWeights, fontStyles,
                        fontFamilies, letterSpacings, textAlign, baseDirection, maxLines, wrapPx, canonicalFloatBits(d))
                : null;
        if (pKey != null) {
            final MeasureEntry hit = paragraphCache.get(pKey);
            if (hit != null && hit.layout != null) {
                paragraphCacheHits++;
                layout = hit.layout;
            }
        }
        if (layout == null) {
            final float baseSize = Float.isFinite(fontSizes[0]) && fontSizes[0] > 0f ? fontSizes[0] : SceneSemantics.DEFAULT_FONT_SIZE;
            final String baseFamily = fontFamilies != null && fontFamilies.length > 0 ? fontFamilies[0] : "";
            final TextPaint paint = THREAD_PAINT.get();
            paint.setTextSize(baseSize * d);
            paint.setTypeface(typeface(fontWeights[0], fontStyles[0] != NvTables.Values.FontStyle.NORMAL, baseFamily));
            final SpannableStringBuilder sb = buildSpannable(
                    text, runStarts, runEnds, fontSizes, fontWeights, fontStyles, fontFamilies, letterSpacings, d);
            final TextPaint layoutPaint = pKey != null ? new TextPaint(paint) : paint;
            final StaticLayout.Builder b = StaticLayout.Builder.obtain(sb, 0, sb.length(), layoutPaint, wrapPx)
                    .setAlignment(layoutAlignment(textAlign, baseDirection))
                    .setTextDirection(textDirection(baseDirection))
                    .setIncludePad(false);
            if (maxLines > 0) b.setMaxLines(maxLines);
            layout = b.build();
            if (pKey != null) {
                paragraphCacheMisses++;
                float widestPx = 0f;
                for (int i = 0; i < layout.getLineCount(); i++) widestPx = Math.max(widestPx, layout.getLineWidth(i));
                paragraphCache.put(pKey, new MeasureEntry((float) Math.ceil(widestPx / d), (float) Math.ceil(layout.getHeight() / d), layout, wrapPx));
            }
        }
        final float xPx = x * d;
        final float yPx = y * d;
        if (layout.getLineCount() == 0 || yPx >= layout.getHeight()) return 0;
        final int line = layout.getLineForVertical((int) Math.floor(yPx));
        if (line < 0 || line >= layout.getLineCount()) return 0;
        if (yPx < layout.getLineTop(line) || yPx >= layout.getLineBottom(line)) return 0;
        if (xPx < layout.getLineLeft(line) || xPx >= layout.getLineRight(line)) return 0;
        int offset = layout.getOffsetForHorizontal(line, xPx);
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
            float[] letterSpacings,
            float density) {
        final SpannableStringBuilder sb = new SpannableStringBuilder(text);
        final int len = text.length();
        for (int k = 0; k < runStarts.length; k++) {
            final int start = Math.max(0, Math.min(runStarts[k], len));
            final int end = Math.max(start, Math.min(runEnds[k], len));
            if (end <= start) continue;
            final float sizePx = (Float.isFinite(fontSizes[k]) && fontSizes[k] > 0f
                    ? fontSizes[k] : SceneSemantics.DEFAULT_FONT_SIZE) * density;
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
                    tp.setTextSize(sizePx);
                    tp.setTypeface(typeface(weight, italic, family));
                    if (ls != 0f && sizePx > 0f) tp.setLetterSpacing((ls * density) / sizePx);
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

    private static float longestWordSpanned(TextPaint paint, SpannableStringBuilder sb) {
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

    private static float longestWord(TextPaint paint, String text) {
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
        final int clamped = Math.max(1, Math.min(1000, weight));
        final String familyKey = fontFamily == null ? "" : fontFamily;
        final String cacheKey = clamped + (italic ? "|1|" : "|0|") + familyKey;
        final Typeface cached = TYPEFACE_CACHE.get(cacheKey);
        if (cached != null) return cached;
        final Typeface base = baseTypeface(fontFamily);
        final Typeface resolved;
        if (Build.VERSION.SDK_INT >= 28) {
            resolved = Typeface.create(base, clamped, italic);
        } else {
            final int style = (clamped >= 600 ? Typeface.BOLD : Typeface.NORMAL) | (italic ? Typeface.ITALIC : 0);
            resolved = Typeface.create(base, style);
        }
        if (resolved != null) TYPEFACE_CACHE.put(cacheKey, resolved);
        return resolved;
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
