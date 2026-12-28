package io.github.nativeview.android.internal;

import android.graphics.Bitmap;
import android.graphics.BlurMaskFilter;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;

import java.util.Arrays;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.Map;

/**
 * Root-scoped LRU cache of blurred {@link Bitmap.Config#ALPHA_8} shadow silhouettes keyed strictly
 * by resolved raster-precision geometry + density (color- and position-independent).
 *
 * <p>Eviction and {@link #clear} drop cache references without calling {@link Bitmap#recycle()} so
 * any in-flight recorded {@link Canvas} display list referencing a cached mask never crashes;
 * Android's native finalizer reclaims unreferenced {@code ALPHA_8} bitmaps safely. Lookups reuse a
 * single mutable probe key for zero allocations on cache hits.
 */
public final class NvShadowMaskCache {
    /** Default budget: 1 MiB of {@code ALPHA_8} shadow masks per root surface. */
    public static final int DEFAULT_MAX_BYTES = 1024 * 1024;
    private static final int MAX_MASK_EDGE_PX = 4096;

    /** Cached blurred alpha mask plus the blur padding (px) around the unblurred shape origin. */
    public static final class Entry {
        public final Bitmap bitmap;
        public final int padPx;
        public final int byteCount;

        Entry(Bitmap bitmap, int padPx, int byteCount) {
            this.bitmap = bitmap;
            this.padPx = padPx;
            this.byteCount = byteCount;
        }
    }

    static final class Key {
        int wBits;
        int hBits;
        int radiusQ;
        boolean continuous;
        int sigmaQ;
        int spreadQ;
        int densityBits;
        byte[] shapeBytes;
        int hash;

        Key() {}

        Key(int wBits, int hBits, int radiusQ, boolean continuous, int sigmaQ, int spreadQ, int densityBits, byte[] shapeBytes) {
            set(wBits, hBits, radiusQ, continuous, sigmaQ, spreadQ, densityBits, shapeBytes);
        }

        void set(int wBits, int hBits, int radiusQ, boolean continuous, int sigmaQ, int spreadQ, int densityBits, byte[] shapeBytes) {
            this.wBits = wBits;
            this.hBits = hBits;
            this.radiusQ = radiusQ;
            this.continuous = continuous;
            this.sigmaQ = sigmaQ;
            this.spreadQ = spreadQ;
            this.densityBits = densityBits;
            this.shapeBytes = shapeBytes;
            int h = wBits;
            h = 31 * h + hBits;
            h = 31 * h + radiusQ;
            h = 31 * h + (continuous ? 1 : 0);
            h = 31 * h + sigmaQ;
            h = 31 * h + spreadQ;
            h = 31 * h + densityBits;
            h = 31 * h + Arrays.hashCode(shapeBytes);
            this.hash = h;
        }

        @Override public int hashCode() { return hash; }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Key)) return false;
            final Key k = (Key) o;
            return hash == k.hash && wBits == k.wBits && hBits == k.hBits && radiusQ == k.radiusQ
                    && continuous == k.continuous && sigmaQ == k.sigmaQ && spreadQ == k.spreadQ
                    && densityBits == k.densityBits && Arrays.equals(shapeBytes, k.shapeBytes);
        }
    }

    private final int maxBytes;
    private final LinkedHashMap<Key, Entry> lru = new LinkedHashMap<>(32, 0.75f, true);
    private final Key probeKey = new Key();
    private final Paint renderPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF scratchBounds = new RectF();
    private int currentBytes;
    private int hits;
    private int misses;
    private int evictions;

    public NvShadowMaskCache() { this(DEFAULT_MAX_BYTES); }

    public NvShadowMaskCache(int maxBytes) {
        this.maxBytes = Math.max(0, maxBytes);
        this.renderPaint.setStyle(Paint.Style.FILL);
        this.renderPaint.setColor(0xFF000000);
    }

    public int maxBytes() { return maxBytes; }
    public int currentBytes() { return currentBytes; }
    public int entryCount() { return lru.size(); }
    public int hits() { return hits; }
    public int misses() { return misses; }
    public int evictions() { return evictions; }

    /** Convenience overload assuming integer pixel extents and {@code density = 1f}. */
    public Entry acquire(
            int wPx, int hPx, float radiusPx, boolean continuous, float sigma, float spreadPx,
            byte[] shapeBytes, Path localShape) {
        return acquire((float) wPx, (float) hPx, radiusPx, continuous, sigma, spreadPx, 1f, shapeBytes, localShape);
    }

    /** Convenience overload accepting integer pixel extents. */
    public Entry acquire(
            int wPx, int hPx, float radiusPx, boolean continuous, float sigma, float spreadPx,
            float density, byte[] shapeBytes, Path localShape) {
        return acquire((float) wPx, (float) hPx, radiusPx, continuous, sigma, spreadPx, density, shapeBytes, localShape);
    }

    /**
     * Looks up or rasterizes a blurred {@code ALPHA_8} mask for {@code localShape}. Keys exact
     * canonical float bits for width/height/radius/spread so distinct fractional silhouettes never
     * collide, returning {@code null} on non-finite/overflowing geometry or when exceeding budget.
     * Cache hits perform zero heap allocations.
     */
    public Entry acquire(
            float wPx, float hPx, float radiusPx, boolean continuous, float sigma, float spreadPx,
            float density, byte[] shapeBytes, Path localShape) {
        if (maxBytes <= 0 || localShape == null) return null;
        if (!Float.isFinite(wPx) || !Float.isFinite(hPx) || !(wPx > 0f) || !(hPx > 0f)
                || !Float.isFinite(radiusPx) || !Float.isFinite(sigma) || !Float.isFinite(spreadPx)
                || !Float.isFinite(density) || !(sigma > 0f) || !(density > 0f)) {
            return null;
        }
        final int wBits = Float.floatToRawIntBits(wPx == 0f ? 0f : wPx);
        final int hBits = Float.floatToRawIntBits(hPx == 0f ? 0f : hPx);
        final int radiusKey = Float.floatToRawIntBits(radiusPx == 0f ? 0f : radiusPx);
        final int sigmaQ = Math.max(1, Math.round(sigma * 4f));
        final int spreadKey = Float.floatToRawIntBits(spreadPx == 0f ? 0f : spreadPx);
        final float qSigma = sigmaQ / 4f;
        final int densityBits = Float.floatToRawIntBits(density);

        final double padDouble = Math.ceil((double) qSigma * 3.0) + 2.0;
        final double wCeil = Math.ceil((double) wPx);
        final double hCeil = Math.ceil((double) hPx);
        if (!Double.isFinite(padDouble) || padDouble < 1.0 || padDouble > MAX_MASK_EDGE_PX
                || !Double.isFinite(wCeil) || !Double.isFinite(hCeil)
                || wCeil > MAX_MASK_EDGE_PX || hCeil > MAX_MASK_EDGE_PX) {
            return null;
        }
        final int padPx = (int) padDouble;
        final long maskWLong = (long) wCeil + 2L * (long) padPx;
        final long maskHLong = (long) hCeil + 2L * (long) padPx;
        if (maskWLong <= 0L || maskHLong <= 0L || maskWLong > MAX_MASK_EDGE_PX || maskHLong > MAX_MASK_EDGE_PX) {
            return null;
        }
        final int maskW = (int) maskWLong;
        final int maskH = (int) maskHLong;
        final int keyExtraBytes = shapeBytes != null ? shapeBytes.length : 0;
        final long minBytes = maskWLong * maskHLong + keyExtraBytes;
        if (minBytes > maxBytes) return null;

        probeKey.set(wBits, hBits, radiusKey, continuous, sigmaQ, spreadKey, densityBits, shapeBytes);
        final Entry existing = lru.get(probeKey);
        if (existing != null && !existing.bitmap.isRecycled()) {
            probeKey.shapeBytes = null;
            hits++;
            return existing;
        }
        if (existing != null) {
            lru.remove(probeKey);
            currentBytes = Math.max(0, currentBytes - existing.byteCount);
        }
        probeKey.shapeBytes = null;
        misses++;

        final Bitmap bmp;
        try {
            bmp = Bitmap.createBitmap(maskW, maskH, Bitmap.Config.ALPHA_8);
        } catch (OutOfMemoryError | IllegalArgumentException e) {
            return null;
        }
        final int allocBytes = bmp.getAllocationByteCount();
        final int bytes = (allocBytes > 0 ? Math.max((int) (maskWLong * maskHLong), allocBytes) : (int) (maskWLong * maskHLong))
                + keyExtraBytes;
        if (bytes > maxBytes) return null;

        final Canvas c = new Canvas(bmp);
        localShape.computeBounds(scratchBounds, true);
        c.translate(padPx - scratchBounds.left, padPx - scratchBounds.top);
        renderPaint.setMaskFilter(new BlurMaskFilter(qSigma, BlurMaskFilter.Blur.NORMAL));
        try {
            c.drawPath(localShape, renderPaint);
        } finally {
            renderPaint.setMaskFilter(null);
        }

        final Entry created = new Entry(bmp, padPx, bytes);
        final byte[] ownedShape = shapeBytes != null ? shapeBytes.clone() : null;
        final Key ownedKey = new Key(wBits, hBits, radiusKey, continuous, sigmaQ, spreadKey, densityBits, ownedShape);
        evictFor(bytes);
        final Entry replaced = lru.put(ownedKey, created);
        if (replaced != null) {
            currentBytes = Math.max(0, currentBytes - replaced.byteCount);
        }
        currentBytes += bytes;
        return created;
    }

    private void evictFor(int incomingBytes) {
        final Iterator<Map.Entry<Key, Entry>> it = lru.entrySet().iterator();
        while (currentBytes + incomingBytes > maxBytes && it.hasNext()) {
            final Map.Entry<Key, Entry> eldest = it.next();
            it.remove();
            currentBytes = Math.max(0, currentBytes - eldest.getValue().byteCount);
            evictions++;
        }
    }

    /** Clears every cached mask reference without eagerly recycling bitmaps in active display lists. */
    public void clear() {
        lru.clear();
        currentBytes = 0;
    }
}
