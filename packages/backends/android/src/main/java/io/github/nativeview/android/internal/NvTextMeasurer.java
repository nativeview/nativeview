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
import io.github.nativeview.host.ParagraphRuns;
import io.github.nativeview.host.ParagraphView;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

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
        final int fontSizeBits, fontWeight, maxWidthBits, densityBits, fontScaleBits, hash;

        MeasureKey(String text, int fontSizeBits, int fontWeight, int maxWidthBits, int densityBits, int fontScaleBits) {
            this.text = text;
            this.fontSizeBits = fontSizeBits;
            this.fontWeight = fontWeight;
            this.maxWidthBits = maxWidthBits;
            this.densityBits = densityBits;
            this.fontScaleBits = fontScaleBits;
            this.hash = ((((text.hashCode() * 31 + fontSizeBits) * 31 + fontWeight) * 31 + maxWidthBits) * 31
                    + densityBits) * 31 + fontScaleBits;
        }

        @Override public int hashCode() { return hash; }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof MeasureKey)) return false;
            final MeasureKey k = (MeasureKey) o;
            return hash == k.hash && fontSizeBits == k.fontSizeBits && fontWeight == k.fontWeight
                    && maxWidthBits == k.maxWidthBits && densityBits == k.densityBits
                    && fontScaleBits == k.fontScaleBits && text.equals(k.text);
        }
    }

    /** Cached measurement metrics paired with a single-consumer handed-off pixel-space {@link StaticLayout}. */
    static final class MeasureEntry {
        final float widthDp;
        final float heightDp;
        final int widthPx;
        final int lineCount;
        final StaticLayout sharedLayout;
        final AtomicReference<StaticLayout> handoffLayout;

        MeasureEntry(float widthDp, float heightDp, int widthPx, StaticLayout handoff, StaticLayout shared) {
            this.widthDp = widthDp;
            this.heightDp = heightDp;
            this.widthPx = widthPx;
            final StaticLayout ref = handoff != null ? handoff : shared;
            this.lineCount = ref != null ? ref.getLineCount() : 0;
            this.sharedLayout = shared;
            this.handoffLayout = handoff != null ? new AtomicReference<>(handoff) : null;
        }
    }

    /** A paragraph laid out at one wrap width, density and font scale. */
    private static final class ParagraphKey {
        final ParagraphRuns runs;
        final int wrapPx, densityBits, fontScaleBits, hash;

        ParagraphKey(ParagraphRuns runs, int wrapPx, int densityBits, int fontScaleBits) {
            this.runs = runs;
            this.wrapPx = wrapPx;
            this.densityBits = densityBits;
            this.fontScaleBits = fontScaleBits;
            this.hash = ((runs.hashCode() * 31 + wrapPx) * 31 + densityBits) * 31 + fontScaleBits;
        }

        @Override public int hashCode() { return hash; }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof ParagraphKey)) return false;
            final ParagraphKey k = (ParagraphKey) o;
            return hash == k.hash && wrapPx == k.wrapPx && densityBits == k.densityBits
                    && fontScaleBits == k.fontScaleBits && runs.equals(k.runs);
        }
    }

    /** Owned key for a direct-buffer {@link ParagraphView} snapshot at one wrap width, density and font scale. */
    private static final class ViewSnapshotKey {
        final ParagraphView.Snapshot snap;
        final int wrapPx, densityBits, fontScaleBits, hash;

        ViewSnapshotKey(ParagraphView.Snapshot snap, int wrapPx, int densityBits, int fontScaleBits) {
            this.snap = snap;
            this.wrapPx = wrapPx;
            this.densityBits = densityBits;
            this.fontScaleBits = fontScaleBits;
            this.hash = ((snap.hashCode() * 31 + wrapPx) * 31 + densityBits) * 31 + fontScaleBits;
        }

        @Override public int hashCode() { return hash; }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (o instanceof ViewSnapshotKey) {
                final ViewSnapshotKey k = (ViewSnapshotKey) o;
                return hash == k.hash && wrapPx == k.wrapPx && densityBits == k.densityBits
                        && fontScaleBits == k.fontScaleBits && snap.equals(k.snap);
            }
            if (o instanceof ViewProbeKey) {
                final ViewProbeKey p = (ViewProbeKey) o;
                return p.matches(this);
            }
            return false;
        }
    }

    /** Zero-allocation thread-local probe matching {@link ViewSnapshotKey} entries in {@link #paragraphCache}. */
    private static final class ViewProbeKey {
        ParagraphView view;
        int wrapPx, densityBits, fontScaleBits, hash;

        void set(ParagraphView view, int wrapPx, int densityBits, int fontScaleBits) {
            this.view = view;
            this.wrapPx = wrapPx;
            this.densityBits = densityBits;
            this.fontScaleBits = fontScaleBits;
            this.hash = ((view.layoutHash() * 31 + wrapPx) * 31 + densityBits) * 31 + fontScaleBits;
        }

        boolean matches(ViewSnapshotKey k) {
            return hash == k.hash && wrapPx == k.wrapPx && densityBits == k.densityBits
                    && fontScaleBits == k.fontScaleBits && view != null && view.layoutEquals(k.snap);
        }

        @Override public int hashCode() { return hash; }
        @Override public boolean equals(Object o) { return this == o || (o instanceof ViewSnapshotKey && matches((ViewSnapshotKey) o)); }
    }

    private static int canonicalFloatBits(float v) { return Float.isNaN(v) ? 0x7fc00000 : (v == 0f ? 0 : Float.floatToRawIntBits(v)); }

    private static final LruCache<String, Typeface> TYPEFACE_CACHE = new LruCache<>(TYPEFACE_CACHE_MAX_ENTRIES);
    private static final ThreadLocal<TextPaint> THREAD_PAINT = ThreadLocal.withInitial(() -> new TextPaint(Paint.ANTI_ALIAS_FLAG));
    private static final ThreadLocal<ViewProbeKey> THREAD_VIEW_PROBE = ThreadLocal.withInitial(ViewProbeKey::new);

    private final Object cacheLock = new Object();
    private final LruCache<MeasureKey, MeasureEntry> measureCache = new LruCache<>(MEASURE_CACHE_MAX_ENTRIES);
    private final LruCache<Object, MeasureEntry> paragraphCache = new LruCache<>(PARAGRAPH_CACHE_MAX_ENTRIES);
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
        if (text.isEmpty()) {
            final TextPaint paint = configureThreadPaint(scaledSizePx, typeface(fontWeight, false), null, null, d);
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
        final TextPaint paint = configureThreadPaint(scaledSizePx, typeface(fontWeight, false), null, null, d);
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
        final StaticLayout layout = NvViewText.configureLayoutBuilder(
                StaticLayout.Builder.obtain(text, 0, text.length(), layoutPaint, wrapPx)).build();
        float widestPx = 0f;
        for (int i = 0; i < layout.getLineCount(); i++) widestPx = Math.max(widestPx, layout.getLineWidth(i));
        final int widestCeilPx = (int) Math.ceil((double) widestPx);
        out[0] = ceilWidthDp(widestPx, d);
        out[1] = (float) Math.ceil(layout.getHeight() / d);
        if (key != null) {
            final MeasureEntry entry = new MeasureEntry(out[0], out[1], widestCeilPx, isMin ? null : layout, null);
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
        if (unbdd != null && unbdd.lineCount <= 1 && unbdd.widthPx <= widthPx) {
            final StaticLayout owned = takeEntryLayout(unbdd);
            if (owned != null) {
                handoffHits.incrementAndGet();
                return owned;
            }
        }
        final MeasureEntry nanEntry = measureCache.get(
                new MeasureKey(text, fsBits, fontWeight, canonicalFloatBits(Float.NaN), dBits, scBits));
        if (nanEntry != null && nanEntry.lineCount <= 1 && nanEntry.widthPx <= widthPx) {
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

    private static TextPaint configureThreadPaint(
            float sizePx, Typeface tf, String variations, String features, float d) {
        final TextPaint paint = THREAD_PAINT.get();
        paint.density = d;
        paint.setLetterSpacing(0f);
        paint.setTextSize(sizePx);
        paint.setTypeface(tf);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) paint.setFontVariationSettings(variations);
        paint.setFontFeatureSettings(features);
        return paint;
    }

    private TextPaint basePaint(float rawSize, int weight, int fontStyle, String family, String variations, String features, float d, float fs) {
        final float baseSize = Float.isFinite(rawSize) && rawSize > 0f ? rawSize : SceneSemantics.DEFAULT_FONT_SIZE;
        return configureThreadPaint(baseSize * d * fs, typeface(weight, fontStyle != NvTables.Values.FontStyle.NORMAL, family), variations, features, d);
    }

    /** A {@link StaticLayout} of {@code sb} with paragraph alignment/direction wrapped at {@code wrapPx}. */
    private static StaticLayout paragraphLayout(
            int textAlign, int baseDirection, int maxLines, SpannableStringBuilder sb, TextPaint paint, int wrapPx) {
        final StaticLayout.Builder b = NvViewText.configureLayoutBuilder(
                StaticLayout.Builder.obtain(sb, 0, sb.length(), paint, wrapPx))
                .setAlignment(NvTextView.layoutAlignment(textAlign, baseDirection))
                .setTextDirection(NvTextView.textDirection(baseDirection));
        if (maxLines > 0) b.setMaxLines(maxLines);
        return b.build();
    }

    private TextPaint viewBasePaint(ParagraphView v, float d, float fs) {
        final int i = PlaceholderSpan.firstTextRunIndex(v);
        return i < 0 ? basePaint(SceneSemantics.DEFAULT_FONT_SIZE, SceneSemantics.DEFAULT_FONT_WEIGHT,
                NvTables.Values.FontStyle.NORMAL, null, null, null, d, fs)
                     : basePaint(v.runFontSize(i), v.runFontWeight(i), v.runFontStyle(i),
                v.runFontFamily(i), v.runVariationsCss(i), v.runFeaturesCss(i), d, fs);
    }

    private TextPaint runsBasePaint(ParagraphRuns p, float d, float fs) {
        final int i = PlaceholderSpan.firstTextRunIndex(p);
        return i < 0 ? basePaint(SceneSemantics.DEFAULT_FONT_SIZE, SceneSemantics.DEFAULT_FONT_WEIGHT,
                NvTables.Values.FontStyle.NORMAL, null, null, null, d, fs)
                     : basePaint(p.fontSizes[i], p.fontWeights[i], p.fontStyles[i], p.family(i), p.variations(i), p.features(i), d, fs);
    }

    private static int clampWrapPx(float px) {
        return (int) Math.max(1f, Math.min(MAX_WRAP, (float) Math.ceil(px)));
    }

    private void putParagraphCache(int epochBefore, Object key, float w, float h, StaticLayout layout) {
        final MeasureEntry entry = new MeasureEntry(w, h, 0, null, layout);
        synchronized (cacheLock) {
            if (cacheEpoch.get() == epochBefore) paragraphCache.put(key, entry);
        }
    }

    private static boolean isNoWrap(int whiteSpace) {
        return whiteSpace == NvTables.Values.WhiteSpace.NO_WRAP || whiteSpace == NvTables.Values.WhiteSpace.PRE;
    }

    private MeasureEntry probeViewCache(ParagraphView v, int wrapPx, int dBits, int fsBits) {
        final ViewProbeKey probe = THREAD_VIEW_PROBE.get();
        probe.set(v, wrapPx, dBits, fsBits);
        try { return paragraphCache.get(probe); } finally { probe.view = null; }
    }

    @Override
    public void measureParagraphView(ParagraphView v, float maxWidth, float[] out) {
        if (v.runCount() == 0) {
            measure(v.text(), SceneSemantics.DEFAULT_FONT_SIZE, SceneSemantics.DEFAULT_FONT_WEIGHT, maxWidth, out);
            return;
        }
        final int epochBefore = cacheEpoch.get();
        final float d = density, fs = fontScale;
        if (v.isEmpty()) {
            out[0] = 0f;
            out[1] = (float) Math.ceil(viewBasePaint(v, d, fs).getFontMetrics(null) / d);
            return;
        }
        final boolean noWrap = isNoWrap(v.whiteSpace());
        final boolean isMin = !noWrap && !Float.isNaN(maxWidth) && !(maxWidth > 0f);
        final boolean cacheable = !isMin && v.textByteLength() <= 1024;
        final int dBits = canonicalFloatBits(d), fsBits = canonicalFloatBits(fs);
        final int wrapPx;
        SpannableStringBuilder sb = null;
        TextPaint paint = null;
        if (noWrap || Float.isNaN(maxWidth) || maxWidth >= MAX_WRAP) wrapPx = (int) MAX_WRAP;
        else if (isMin) {
            paint = viewBasePaint(v, d, fs);
            sb = NvTextView.buildMeasureSpannable(v, d, fs);
            wrapPx = clampWrapPx(NvTextView.longestWordSpanned(paint, sb, (int) MAX_WRAP));
        } else wrapPx = clampWrapPx(maxWidth * d);
        if (cacheable) {
            final MeasureEntry hit = probeViewCache(v, wrapPx, dBits, fsBits);
            if (hit != null) {
                paragraphCacheHits.incrementAndGet();
                out[0] = hit.widthDp;
                out[1] = hit.heightDp;
                return;
            }
            paragraphCacheMisses.incrementAndGet();
        }
        if (paint == null) paint = viewBasePaint(v, d, fs);
        if (sb == null) sb = NvTextView.buildMeasureSpannable(v, d, fs);
        final StaticLayout layout = paragraphLayout(
                v.textAlign(), v.baseDirection(), v.maxLines(), sb, cacheable ? new TextPaint(paint) : paint, wrapPx);
        out[0] = ceilWidthDp(widestClampedPx(layout, v.maxLines()), d);
        out[1] = (float) Math.ceil(clampedHeightPx(layout, v.maxLines()) / d);
        if (cacheable) putParagraphCache(epochBefore, new ViewSnapshotKey(v.snapshot(), wrapPx, dBits, fsBits), out[0], out[1], layout);
    }

    @Override
    public int hitTestParagraphView(ParagraphView v, float boxWidth, float x, float y) {
        if (v.isEmpty() || v.runCount() == 0 || !Float.isFinite(x) || !Float.isFinite(y) || x < 0f || y < 0f) return 0;
        final int epochBefore = cacheEpoch.get();
        final float d = density, fs = fontScale;
        final float wrapAtPx = (isNoWrap(v.whiteSpace()) || !Float.isFinite(boxWidth) || boxWidth <= 0f || boxWidth >= MAX_WRAP)
                ? MAX_WRAP : boxWidth * d;
        final int wrapPx = (int) Math.max(1f, Math.min(MAX_WRAP, (float) Math.ceil(wrapAtPx)));
        final boolean cacheable = v.textByteLength() <= 1024;
        final int dBits = canonicalFloatBits(d), fsBits = canonicalFloatBits(fs);
        StaticLayout layout = null;
        if (cacheable) {
            final MeasureEntry hit = probeViewCache(v, wrapPx, dBits, fsBits);
            if (hit != null && hit.sharedLayout != null) {
                paragraphCacheHits.incrementAndGet();
                layout = hit.sharedLayout;
            }
        }
        if (layout == null) {
            final TextPaint paint = viewBasePaint(v, d, fs);
            layout = paragraphLayout(v.textAlign(), v.baseDirection(), v.maxLines(),
                    NvTextView.buildMeasureSpannable(v, d, fs), cacheable ? new TextPaint(paint) : paint, wrapPx);
            if (cacheable) {
                paragraphCacheMisses.incrementAndGet();
                putParagraphCache(epochBefore, new ViewSnapshotKey(v.snapshot(), wrapPx, dBits, fsBits),
                        ceilWidthDp(widestClampedPx(layout, v.maxLines()), d),
                        (float) Math.ceil(clampedHeightPx(layout, v.maxLines()) / d), layout);
            }
        }
        final int offset = hitTestLayoutOffset(layout, x * d, y * d);
        return offset < 0 ? 0 : v.hitTestNodeIdAtUtf16Offset(offset);
    }

    @Override
    public int layoutParagraphPlaceholdersView(
            ParagraphView v, float maxWidth, float[] outSize, int[] outNodeIds, float[] outRects) {
        if (v.isEmpty() || v.runCount() == 0) { outSize[0] = 0f; outSize[1] = 0f; return 0; }
        final float d = density, fs = fontScale;
        final boolean noWrap = isNoWrap(v.whiteSpace()), isMin = !noWrap && !Float.isNaN(maxWidth) && !(maxWidth > 0f);
        final TextPaint paint = viewBasePaint(v, d, fs);
        final SpannableStringBuilder sb = NvTextView.buildMeasureSpannable(v, d, fs);
        final int wrapPx = (noWrap || Float.isNaN(maxWidth) || maxWidth >= MAX_WRAP) ? (int) MAX_WRAP
                : isMin ? clampWrapPx(NvTextView.longestWordSpanned(paint, sb, (int) MAX_WRAP)) : clampWrapPx(maxWidth * d);
        final StaticLayout layout = paragraphLayout(v.textAlign(), v.baseDirection(), v.maxLines(), sb, paint, wrapPx);
        outSize[0] = ceilWidthDp(widestClampedPx(layout, v.maxLines()), d);
        outSize[1] = (float) Math.ceil(clampedHeightPx(layout, v.maxLines()) / d);
        return PlaceholderSpan.extractLayoutPlaceholders(v, layout, d, outNodeIds, outRects);
    }

    private static int hitTestLayoutOffset(StaticLayout layout, float xPx, float yPx) {
        if (layout.getLineCount() == 0 || yPx >= layout.getHeight()) return -1;
        final int line = layout.getLineForVertical((int) Math.floor(yPx));
        if (line < 0 || line >= layout.getLineCount()) return -1;
        if (yPx < layout.getLineTop(line) || yPx >= layout.getLineBottom(line)) return -1;
        if (xPx < layout.getLineLeft(line) || xPx >= layout.getLineRight(line)) return -1;
        int offset = layout.getOffsetForHorizontal(line, xPx);
        final int lineStart = layout.getLineStart(line), lineEnd = layout.getLineVisibleEnd(line);
        if (offset >= lineEnd && offset > lineStart) offset--;
        return (offset < lineStart || offset >= lineEnd) ? -1 : offset;
    }

    @Override
    public void measureParagraph(ParagraphRuns p, float maxWidth, float[] out) {
        if (p.size() == 0) {
            measure(p.text, SceneSemantics.DEFAULT_FONT_SIZE, SceneSemantics.DEFAULT_FONT_WEIGHT, maxWidth, out);
            return;
        }
        final int epochBefore = cacheEpoch.get();
        final float d = density, fs = fontScale;
        final TextPaint paint = runsBasePaint(p, d, fs);
        if (p.text.isEmpty()) { out[0] = 0f; out[1] = (float) Math.ceil(paint.getFontMetrics(null) / d); return; }
        final boolean noWrap = isNoWrap(p.whiteSpace), isMin = !noWrap && !Float.isNaN(maxWidth) && !(maxWidth > 0f);
        final int wrapPx;
        SpannableStringBuilder sb = null;
        if (noWrap || Float.isNaN(maxWidth) || maxWidth >= MAX_WRAP) wrapPx = (int) MAX_WRAP;
        else if (isMin) { sb = NvTextView.buildMeasureSpannable(p, d, fs); wrapPx = clampWrapPx(NvTextView.longestWordSpanned(paint, sb, (int) MAX_WRAP)); }
        else wrapPx = clampWrapPx(maxWidth * d);
        final ParagraphKey pKey = !isMin && p.text.length() <= 1024
                ? new ParagraphKey(p, wrapPx, canonicalFloatBits(d), canonicalFloatBits(fs)) : null;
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
        if (sb == null) sb = NvTextView.buildMeasureSpannable(p, d, fs);
        final StaticLayout layout = paragraphLayout(
                p.textAlign, p.baseDirection, p.maxLines, sb, pKey != null ? new TextPaint(paint) : paint, wrapPx);
        out[0] = ceilWidthDp(widestClampedPx(layout, p.maxLines), d);
        out[1] = (float) Math.ceil(clampedHeightPx(layout, p.maxLines) / d);
        if (pKey != null) putParagraphCache(epochBefore, pKey, out[0], out[1], layout);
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
    public int hitTestParagraph(ParagraphRuns p, float boxWidth, float x, float y) {
        if (p.text.isEmpty() || p.size() == 0 || !Float.isFinite(x) || !Float.isFinite(y) || x < 0f || y < 0f) {
            return 0;
        }
        final int epochBefore = cacheEpoch.get();
        final float d = density;
        final float fs = fontScale;
        final int wrapPx = (isNoWrap(p.whiteSpace) || !Float.isFinite(boxWidth) || boxWidth <= 0f || boxWidth >= MAX_WRAP)
                ? (int) MAX_WRAP : clampWrapPx(boxWidth * d);
        StaticLayout layout = null;
        final ParagraphKey pKey = p.text.length() <= 1024
                ? new ParagraphKey(p, wrapPx, canonicalFloatBits(d), canonicalFloatBits(fs)) : null;
        if (pKey != null) {
            final MeasureEntry hit = paragraphCache.get(pKey);
            if (hit != null && hit.sharedLayout != null) { paragraphCacheHits.incrementAndGet(); layout = hit.sharedLayout; }
        }
        if (layout == null) {
            final TextPaint paint = runsBasePaint(p, d, fs);
            layout = paragraphLayout(p.textAlign, p.baseDirection, p.maxLines,
                    NvTextView.buildMeasureSpannable(p, d, fs), pKey != null ? new TextPaint(paint) : paint, wrapPx);
            if (pKey != null) {
                paragraphCacheMisses.incrementAndGet();
                putParagraphCache(epochBefore, pKey,
                        ceilWidthDp(widestClampedPx(layout, p.maxLines), d),
                        (float) Math.ceil(clampedHeightPx(layout, p.maxLines) / d), layout);
            }
        }
        final int offset = hitTestLayoutOffset(layout, x * d, y * d);
        if (offset < 0) return 0;
        for (int k = 0; k < p.size(); k++) {
            if (offset >= p.starts[k] && offset < p.ends[k]) {
                return (p.flags[k] & NvRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0 ? 0 : p.nodeIds[k];
            }
        }
        return 0;
    }

    private static float ceilWidthDp(float widestPx, float d) { return widestPx > 0f ? ceilPhysicalPxToDp(widestPx + 1f, d) : 0f; }
    /** Ceils {@code widestPx} to a physical pixel boundary so {@code round(dp * d) >= ceil(widestPx)}. */
    public static float ceilPhysicalPxToDp(float widestPx, float d) {
        if (!Float.isFinite(widestPx) || widestPx <= 0f) return 0f;
        final float effD = Float.isFinite(d) && d > 0f ? d : 1f;
        final double physPx = Math.ceil((double) widestPx);
        float dp = (float) (physPx / (double) effD);
        return ((double) dp * (double) effD < physPx || Math.round(dp * effD) < (int) physPx) ? Math.nextUp(dp) : dp;
    }

    public static Typeface typeface(int weight, boolean italic) { return typeface(weight, italic, null); }

    /** CSS {@code font-family} list, weight ({@code 100..900}), and italic as an Android typeface. */
    public static Typeface typeface(int weight, boolean italic, String fontFamily) {
        final int clamped = Math.max(1, Math.min(1000, weight));
        final String cacheKey = clamped + (italic ? "|1|" : "|0|") + (fontFamily == null ? "" : fontFamily);
        final Typeface cached = TYPEFACE_CACHE.get(cacheKey);
        if (cached != null) return cached;
        final Typeface base = baseTypeface(fontFamily);
        final Typeface resolved = Build.VERSION.SDK_INT >= 28
                ? Typeface.create(base, clamped, italic)
                : Typeface.create(base, (clamped >= 600 ? Typeface.BOLD : Typeface.NORMAL) | (italic ? Typeface.ITALIC : 0));
        if (resolved != null) TYPEFACE_CACHE.put(cacheKey, resolved);
        return resolved;
    }

    public static Typeface baseTypeface(String fontFamily) {
        if (fontFamily == null || fontFamily.isEmpty()) return Typeface.DEFAULT;
        for (int pos = 0, len = fontFamily.length(); pos < len; ) {
            int comma = fontFamily.indexOf(',', pos);
            if (comma < 0) comma = len;
            String token = fontFamily.substring(pos, comma).trim();
            pos = comma + 1;
            if (token.length() >= 2 && ((token.startsWith("\"") && token.endsWith("\"")) || (token.startsWith("'") && token.endsWith("'")))) {
                token = token.substring(1, token.length() - 1).trim();
            }
            if (token.isEmpty()) continue;
            switch (token.toLowerCase(java.util.Locale.ROOT)) {
                case "monospace": case "ui-monospace": return Typeface.MONOSPACE;
                case "serif": case "ui-serif": return Typeface.SERIF;
                case "sans-serif": case "ui-sans-serif": return Typeface.SANS_SERIF;
                case "system-ui": return Typeface.DEFAULT;
                default: {
                    final Typeface created = Typeface.create(token, Typeface.NORMAL);
                    if (created != null && !Typeface.DEFAULT.equals(created)) return created;
                    break;
                }
            }
        }
        return Typeface.DEFAULT;
    }
}
