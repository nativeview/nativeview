package io.github.nativeview.android.internal;

import android.graphics.Paint;
import android.graphics.Typeface;
import android.os.Build;
import android.text.SpannableStringBuilder;
import android.text.StaticLayout;
import android.text.TextDirectionHeuristics;
import android.text.TextPaint;
import android.util.LruCache;

import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.util.Arrays;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;

/**
 * Thread-safe host text measurer backed by Android's text stack ({@link StaticLayout} over a
 * {@link TextPaint}), so runtime layout sizes text identically to the views that render it.
 *
 * <p>Safe to invoke off the main thread: uses a per-thread scratch {@link TextPaint} and caches
 * immutable {@link StaticLayout} snapshots in bounded synchronized {@link LruCache}s for direct
 * handoff to {@link NvTextView} first draw without duplicating {@link StaticLayout.Builder} work.
 */
public final class NvTextMeasurer implements NativeRuntime.TextMeasurer {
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
        final int fontScaleBits;
        final int hash;

        MeasureKey(String text, int fontSizeBits, int fontWeight, int maxWidthBits, int densityBits, int fontScaleBits) {
            this.text = text;
            this.fontSizeBits = fontSizeBits;
            this.fontWeight = fontWeight;
            this.maxWidthBits = maxWidthBits;
            this.densityBits = densityBits;
            this.fontScaleBits = fontScaleBits;
            int h = text.hashCode();
            h = 31 * h + fontSizeBits;
            h = 31 * h + fontWeight;
            h = 31 * h + maxWidthBits;
            h = 31 * h + densityBits;
            h = 31 * h + fontScaleBits;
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
                    && fontScaleBits == k.fontScaleBits
                    && text.equals(k.text);
        }
    }

    /** Cached measurement metrics paired with a single-consumer handed-off pixel-space {@link StaticLayout}. */
    static final class MeasureEntry {
        final float widthDp;
        final float heightDp;
        final int lineCount;
        final StaticLayout sharedLayout;
        final AtomicReference<StaticLayout> handoffLayout;

        MeasureEntry(float widthDp, float heightDp, StaticLayout handoff, StaticLayout shared) {
            this.widthDp = widthDp;
            this.heightDp = heightDp;
            final StaticLayout ref = handoff != null ? handoff : shared;
            this.lineCount = ref != null ? ref.getLineCount() : 0;
            this.sharedLayout = shared;
            this.handoffLayout = handoff != null ? new AtomicReference<>(handoff) : null;
        }
    }

    private static final class ParagraphKey {
        final String text;
        final int[] runStarts, runEnds, fontWeights, fontStyles;
        final int[] fontSizeBits, letterSpacingBits;
        final String[] fontFamilies;
        final String[] fontVariations;
        final int textAlign, baseDirection, maxLines, wrapPx, densityBits, fontScaleBits, hash;

        ParagraphKey(
                String text, int[] runStarts, int[] runEnds, float[] fontSizes, int[] fontWeights,
                int[] fontStyles, String[] fontFamilies, String[] fontVariations, float[] letterSpacings,
                int textAlign, int baseDirection, int maxLines, int wrapPx, int densityBits, int fontScaleBits) {
            this.text = text;
            this.runStarts = runStarts.clone();
            this.runEnds = runEnds.clone();
            this.fontWeights = fontWeights.clone();
            this.fontStyles = fontStyles.clone();
            this.fontFamilies = fontFamilies != null ? fontFamilies.clone() : new String[0];
            this.fontVariations = fontVariations != null ? fontVariations.clone() : new String[0];
            this.fontSizeBits = new int[fontSizes.length];
            for (int i = 0; i < fontSizes.length; i++) this.fontSizeBits[i] = canonicalFloatBits(fontSizes[i]);
            this.letterSpacingBits = new int[letterSpacings.length];
            for (int i = 0; i < letterSpacings.length; i++) this.letterSpacingBits[i] = canonicalFloatBits(letterSpacings[i]);
            this.textAlign = textAlign;
            this.baseDirection = baseDirection;
            this.maxLines = maxLines;
            this.wrapPx = wrapPx;
            this.densityBits = densityBits;
            this.fontScaleBits = fontScaleBits;
            int h = text.hashCode();
            h = 31 * h + Arrays.hashCode(this.runStarts);
            h = 31 * h + Arrays.hashCode(this.runEnds);
            h = 31 * h + Arrays.hashCode(this.fontSizeBits);
            h = 31 * h + Arrays.hashCode(this.fontWeights);
            h = 31 * h + Arrays.hashCode(this.fontStyles);
            h = 31 * h + Arrays.hashCode(this.fontFamilies);
            h = 31 * h + Arrays.hashCode(this.fontVariations);
            h = 31 * h + Arrays.hashCode(this.letterSpacingBits);
            h = 31 * h + textAlign;
            h = 31 * h + baseDirection;
            h = 31 * h + maxLines;
            h = 31 * h + wrapPx;
            h = 31 * h + densityBits;
            h = 31 * h + fontScaleBits;
            this.hash = h;
        }

        @Override public int hashCode() { return hash; }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof ParagraphKey)) return false;
            final ParagraphKey k = (ParagraphKey) o;
            return hash == k.hash && textAlign == k.textAlign && baseDirection == k.baseDirection
                    && maxLines == k.maxLines && wrapPx == k.wrapPx
                    && densityBits == k.densityBits && fontScaleBits == k.fontScaleBits
                    && text.equals(k.text)
                    && Arrays.equals(runStarts, k.runStarts) && Arrays.equals(runEnds, k.runEnds)
                    && Arrays.equals(fontSizeBits, k.fontSizeBits) && Arrays.equals(fontWeights, k.fontWeights)
                    && Arrays.equals(fontStyles, k.fontStyles) && Arrays.equals(fontFamilies, k.fontFamilies)
                    && Arrays.equals(fontVariations, k.fontVariations)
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

    private final Object cacheLock = new Object();
    private final LruCache<MeasureKey, MeasureEntry> measureCache =
            new LruCache<>(MEASURE_CACHE_MAX_ENTRIES);
    private final LruCache<ParagraphKey, MeasureEntry> paragraphCache =
            new LruCache<>(PARAGRAPH_CACHE_MAX_ENTRIES);
    private final AtomicInteger cacheEpoch = new AtomicInteger(1);
    private volatile float density = 1f;
    private volatile float fontScale = 1f;
    public final AtomicInteger measureCacheHits = new AtomicInteger();
    public final AtomicInteger measureCacheMisses = new AtomicInteger();
    public final AtomicInteger paragraphCacheHits = new AtomicInteger();
    public final AtomicInteger paragraphCacheMisses = new AtomicInteger();
    public final AtomicInteger handoffHits = new AtomicInteger();

    public void setDensity(float nextDensity) {
        if (!Float.isFinite(nextDensity) || nextDensity <= 0f || Math.abs(nextDensity - density) <= 1e-4f) return;
        synchronized (cacheLock) {
            density = nextDensity;
            clearCacheLocked();
        }
    }

    public void setFontScale(float nextFontScale) {
        if (!Float.isFinite(nextFontScale) || nextFontScale <= 0f || Math.abs(nextFontScale - fontScale) <= 1e-4f) return;
        synchronized (cacheLock) {
            fontScale = nextFontScale;
            clearCacheLocked();
        }
    }

    public float density() { return density; }
    public float fontScale() { return fontScale; }
    public int cacheEpoch() { return cacheEpoch.get(); }
    public int measureCacheSize() { return measureCache.size(); }
    public int paragraphCacheSize() { return paragraphCache.size(); }

    public void clearCache() {
        synchronized (cacheLock) {
            clearCacheLocked();
        }
    }

    private void clearCacheLocked() {
        cacheEpoch.incrementAndGet();
        measureCache.evictAll();
        paragraphCache.evictAll();
    }

    public static void clearTypefaceCache() {
        TYPEFACE_CACHE.evictAll();
    }

    @Override
    public void measure(String text, float fontSize, int fontWeight, float maxWidth, float[] out) {
        final float effSize = Float.isFinite(fontSize) && fontSize > 0f ? fontSize : SceneSemantics.DEFAULT_FONT_SIZE;
        final int epochBefore = cacheEpoch.get();
        final float d = density;
        final float fs = fontScale;
        final float scaledSizePx = effSize * d * fs;
        final TextPaint paint = THREAD_PAINT.get();
        if (text.isEmpty()) {
            paint.setTextSize(scaledSizePx);
            paint.setTypeface(typeface(fontWeight, false));
            out[0] = 0f;
            out[1] = (float) Math.ceil(paint.getFontMetrics(null) / d);
            return;
        }
        final boolean cacheable = text.length() <= 512;
        final float normMaxWidth = Float.isNaN(maxWidth)
                ? Float.NaN
                : (maxWidth >= MAX_WRAP ? MAX_WRAP : (maxWidth <= 0f ? 0f : maxWidth));
        final MeasureKey key;
        if (cacheable) {
            key = new MeasureKey(
                    text, canonicalFloatBits(effSize), fontWeight,
                    canonicalFloatBits(normMaxWidth), canonicalFloatBits(d), canonicalFloatBits(fs));
            final MeasureEntry hit = measureCache.get(key);
            if (hit != null) {
                measureCacheHits.incrementAndGet();
                out[0] = hit.widthDp;
                out[1] = hit.heightDp;
                return;
            }
            measureCacheMisses.incrementAndGet();
        } else {
            key = null;
        }
        paint.setTextSize(scaledSizePx);
        paint.setTypeface(typeface(fontWeight, false));
        final boolean isMin = !Float.isNaN(maxWidth) && !(maxWidth > 0f);
        final float wrapAtPx;
        if (isMin) {
            wrapAtPx = NvTextView.longestWord(paint, text);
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
        out[0] = ceilWidthDp(widestPx, d);
        out[1] = (float) Math.ceil(layout.getHeight() / d);
        if (key != null) {
            final MeasureEntry entry = new MeasureEntry(out[0], out[1], isMin ? null : layout, null);
            synchronized (cacheLock) {
                if (cacheEpoch.get() == epochBefore) {
                    measureCache.put(key, entry);
                }
            }
        }
    }

    /**
     * Takes exclusive single-view ownership of a handed-off pixel-space {@link StaticLayout} for
     * plain single-style LTR text so no two views or threads ever alias or race on its {@link TextPaint}.
     */
    public StaticLayout takePlainHandoff(
            String text, float fontSize, int fontWeight, boolean italic, String fontFamily,
            float letterSpacing, int align, int baseDir, int widthPx) {
        if (text == null || text.isEmpty() || text.length() > 512 || widthPx <= 0) return null;
        if (italic || (fontFamily != null && !fontFamily.isEmpty()) || letterSpacing != 0f) return null;
        if (baseDir == NvRuntimeAbi.BASE_DIR_RTL) return null;
        if (align != NvTables.Values.TextAlign.START && align != NvTables.Values.TextAlign.LEFT) return null;
        // StaticLayout default heuristic is FIRSTSTRONG_LTR: never hand off RTL-first text into
        // an LTR or tight-fit box where direction/alignment would disagree with TextView.
        if (TextDirectionHeuristics.FIRSTSTRONG_LTR.isRtl(text, 0, text.length())) return null;
        final float effSize = Float.isFinite(fontSize) && fontSize > 0f ? fontSize : SceneSemantics.DEFAULT_FONT_SIZE;
        final float d = density;
        final float fs = fontScale;
        final int fsBits = canonicalFloatBits(effSize);
        final int dBits = canonicalFloatBits(d);
        final int scBits = canonicalFloatBits(fs);
        final MeasureEntry exact = measureCache.get(
                new MeasureKey(text, fsBits, fontWeight, canonicalFloatBits(widthPx / d), dBits, scBits));
        final StaticLayout exactOwned = takeEntryLayout(exact);
        if (exactOwned != null) {
            handoffHits.incrementAndGet();
            return exactOwned;
        }
        final MeasureEntry unbdd = measureCache.get(
                new MeasureKey(text, fsBits, fontWeight, canonicalFloatBits(MAX_WRAP), dBits, scBits));
        if (unbdd != null && unbdd.lineCount <= 1 && Math.ceil(unbdd.widthDp * d) <= widthPx) {
            final StaticLayout owned = takeEntryLayout(unbdd);
            if (owned != null) {
                handoffHits.incrementAndGet();
                return owned;
            }
        }
        final MeasureEntry nanEntry = measureCache.get(
                new MeasureKey(text, fsBits, fontWeight, canonicalFloatBits(Float.NaN), dBits, scBits));
        if (nanEntry != null && nanEntry.lineCount <= 1 && Math.ceil(nanEntry.widthDp * d) <= widthPx) {
            final StaticLayout owned = takeEntryLayout(nanEntry);
            if (owned != null) {
                handoffHits.incrementAndGet();
                return owned;
            }
        }
        return null;
    }

    private static StaticLayout takeEntryLayout(MeasureEntry entry) {
        return entry != null && entry.handoffLayout != null ? entry.handoffLayout.getAndSet(null) : null;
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
            String[] fontVariations,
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
        final int epochBefore = cacheEpoch.get();
        final float d = density;
        final float fs = fontScale;
        final float baseSize = Float.isFinite(fontSizes[0]) && fontSizes[0] > 0f ? fontSizes[0] : SceneSemantics.DEFAULT_FONT_SIZE;
        final String baseFamily = fontFamilies != null && fontFamilies.length > 0 ? fontFamilies[0] : "";
        final String baseFv = fontVariations != null && fontVariations.length > 0 && fontVariations[0] != null
                && !fontVariations[0].isEmpty() ? fontVariations[0] : null;
        final TextPaint paint = THREAD_PAINT.get();
        paint.setTextSize(baseSize * d * fs);
        paint.setTypeface(typeface(fontWeights[0], fontStyles[0] != NvTables.Values.FontStyle.NORMAL, baseFamily));
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) paint.setFontVariationSettings(baseFv);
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
            sb = NvTextView.buildMeasureSpannable(
                    text, runStarts, runEnds, fontSizes, fontWeights, fontStyles, fontFamilies, fontVariations, letterSpacings, d, fs);
            wrapPx = (int) Math.max(1f, Math.min(MAX_WRAP, (float) Math.ceil(NvTextView.longestWordSpanned(paint, sb, (int) MAX_WRAP))));
        } else {
            wrapPx = (int) Math.max(1f, Math.min(MAX_WRAP, (float) Math.ceil(maxWidth * d)));
        }
        final ParagraphKey pKey = !isMin && text.length() <= 1024
                ? new ParagraphKey(text, runStarts, runEnds, fontSizes, fontWeights, fontStyles,
                        fontFamilies, fontVariations, letterSpacings, textAlign, baseDirection, maxLines, wrapPx,
                        canonicalFloatBits(d), canonicalFloatBits(fs))
                : null;
        if (pKey != null) {
            final MeasureEntry hit = paragraphCache.get(pKey);
            if (hit != null) {
                paragraphCacheHits.incrementAndGet();
                out[0] = hit.widthDp;
                out[1] = hit.heightDp;
                return;
            }
            paragraphCacheMisses.incrementAndGet();
        }
        if (sb == null) {
            sb = NvTextView.buildMeasureSpannable(
                    text, runStarts, runEnds, fontSizes, fontWeights, fontStyles, fontFamilies, fontVariations, letterSpacings, d, fs);
        }
        final TextPaint layoutPaint = pKey != null ? new TextPaint(paint) : paint;
        final StaticLayout.Builder b = StaticLayout.Builder.obtain(sb, 0, sb.length(), layoutPaint, wrapPx)
                .setAlignment(NvTextView.layoutAlignment(textAlign, baseDirection))
                .setTextDirection(NvTextView.textDirection(baseDirection))
                .setIncludePad(false);
        if (maxLines > 0) b.setMaxLines(maxLines);
        final StaticLayout layout = b.build();
        out[0] = ceilWidthDp(widestClampedPx(layout, maxLines), d);
        out[1] = (float) Math.ceil(clampedHeightPx(layout, maxLines) / d);
        if (pKey != null) {
            final MeasureEntry entry = new MeasureEntry(out[0], out[1], null, layout);
            synchronized (cacheLock) {
                if (cacheEpoch.get() == epochBefore) {
                    paragraphCache.put(pKey, entry);
                }
            }
        }
    }

    /** Lines `layout` paints under `maxLines` (`setMaxLines` without ellipsize still lays out every line). */
    private static int clampedLines(StaticLayout layout, int maxLines) {
        return maxLines > 0 ? Math.min(layout.getLineCount(), maxLines) : layout.getLineCount();
    }

    private static float widestClampedPx(StaticLayout layout, int maxLines) {
        float widestPx = 0f;
        for (int i = 0, n = clampedLines(layout, maxLines); i < n; i++) widestPx = Math.max(widestPx, layout.getLineWidth(i));
        return widestPx;
    }

    private static int clampedHeightPx(StaticLayout layout, int maxLines) {
        final int lines = clampedLines(layout, maxLines);
        return lines > 0 && lines < layout.getLineCount() ? layout.getLineBottom(lines - 1) : layout.getHeight();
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
            String[] fontVariations,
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
        final int epochBefore = cacheEpoch.get();
        final float d = density;
        final float fs = fontScale;
        final boolean noWrap = whiteSpace == NvTables.Values.WhiteSpace.NO_WRAP
                || whiteSpace == NvTables.Values.WhiteSpace.PRE;
        final float wrapAtPx = (noWrap || !Float.isFinite(boxWidth) || boxWidth <= 0f || boxWidth >= MAX_WRAP)
                ? MAX_WRAP : boxWidth * d;
        final int wrapPx = (int) Math.max(1f, Math.min(MAX_WRAP, (float) Math.ceil(wrapAtPx)));
        StaticLayout layout = null;
        final ParagraphKey pKey = text.length() <= 1024
                ? new ParagraphKey(text, runStarts, runEnds, fontSizes, fontWeights, fontStyles,
                        fontFamilies, fontVariations, letterSpacings, textAlign, baseDirection, maxLines, wrapPx,
                        canonicalFloatBits(d), canonicalFloatBits(fs))
                : null;
        if (pKey != null) {
            final MeasureEntry hit = paragraphCache.get(pKey);
            if (hit != null && hit.sharedLayout != null) {
                paragraphCacheHits.incrementAndGet();
                layout = hit.sharedLayout;
            }
        }
        if (layout == null) {
            final float baseSize = Float.isFinite(fontSizes[0]) && fontSizes[0] > 0f ? fontSizes[0] : SceneSemantics.DEFAULT_FONT_SIZE;
            final String baseFamily = fontFamilies != null && fontFamilies.length > 0 ? fontFamilies[0] : "";
            final String baseFv = fontVariations != null && fontVariations.length > 0 && fontVariations[0] != null
                    && !fontVariations[0].isEmpty() ? fontVariations[0] : null;
            final TextPaint paint = THREAD_PAINT.get();
            paint.setTextSize(baseSize * d * fs);
            paint.setTypeface(typeface(fontWeights[0], fontStyles[0] != NvTables.Values.FontStyle.NORMAL, baseFamily));
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) paint.setFontVariationSettings(baseFv);
            final SpannableStringBuilder sb = NvTextView.buildMeasureSpannable(
                    text, runStarts, runEnds, fontSizes, fontWeights, fontStyles, fontFamilies, fontVariations, letterSpacings, d, fs);
            final TextPaint layoutPaint = pKey != null ? new TextPaint(paint) : paint;
            final StaticLayout.Builder b = StaticLayout.Builder.obtain(sb, 0, sb.length(), layoutPaint, wrapPx)
                    .setAlignment(NvTextView.layoutAlignment(textAlign, baseDirection))
                    .setTextDirection(NvTextView.textDirection(baseDirection))
                    .setIncludePad(false);
            if (maxLines > 0) b.setMaxLines(maxLines);
            layout = b.build();
            if (pKey != null) {
                paragraphCacheMisses.incrementAndGet();
                final MeasureEntry entry = new MeasureEntry(
                        ceilWidthDp(widestClampedPx(layout, maxLines), d),
                        (float) Math.ceil(clampedHeightPx(layout, maxLines) / d), null, layout);
                synchronized (cacheLock) {
                    if (cacheEpoch.get() == epochBefore) {
                        paragraphCache.put(pKey, entry);
                    }
                }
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

    private static float ceilWidthDp(float widestPx, float d) {
        if (widestPx <= 0f) return 0f;
        final float slackPx = d != (float) Math.floor(d) ? 1f : 0f;
        return (float) Math.ceil((widestPx + slackPx) / d);
    }

    /** CSS weight ({@code 100..900}) and italic as an Android typeface. */
    public static Typeface typeface(int weight, boolean italic) {
        return typeface(weight, italic, null);
    }

    /** CSS {@code font-family} list, weight ({@code 100..900}), and italic as an Android typeface. */
    public static Typeface typeface(int weight, boolean italic, String fontFamily) {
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

    public static Typeface baseTypeface(String fontFamily) {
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
