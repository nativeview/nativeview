package dev.nve.modules.gauge;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.os.Build;
import android.util.LruCache;
import android.view.View;
import android.widget.RemoteViews;
import dev.nve.host.Rgba;
import java.util.Objects;

/**
 * Zero-AndroidX Android {@link RemoteViews} builder for {@link GaugeModel}.
 *
 * <ul>
 *   <li>Linear styles ({@code LINEAR}, {@code LINEAR_CAPACITY}): horizontal {@code ProgressBar}
 *       ({@code R.layout.nve_w_gauge_linear}) scaled to {@value #PROGRESS_MAX} with label/value
 *       {@code TextView}s and API 31+ {@code ColorStateList} tinting.
 *   <li>Circular styles ({@code CIRCULAR}, {@code CIRCULAR_CAPACITY}): bounded LRU-cached
 *       {@link Bitmap} arc ring ({@code Canvas.drawArc}) bound into {@code R.layout.nve_w_gauge_circular}.
 * </ul>
 */
public final class GaugeRemoteViews {
    /** Fixed progress scale passed to {@link RemoteViews#setProgressBar}. */
    public static final int PROGRESS_MAX = 1000;

    /** Maximum pixel diameter of a circular gauge ring bitmap. */
    public static final int MAX_RING_DIM_PX = 256;

    /** Default foreground ring accent ARGB when the gauge row carries no explicit tint. */
    public static final int DEFAULT_PROGRESS_ARGB = 0xFF007AFF;

    /** Default subtle circular gauge track ARGB. */
    public static final int DEFAULT_TRACK_ARGB = 0x338E8E93;

    /** Default LRU ring bitmap cache budget (1 MiB). */
    public static final int DEFAULT_CACHE_MAX_BYTES = 1024 * 1024;

    private static final LruCache<RingCacheKey, Bitmap> RING_CACHE =
            new LruCache<RingCacheKey, Bitmap>(DEFAULT_CACHE_MAX_BYTES) {
                @Override
                protected int sizeOf(RingCacheKey key, Bitmap value) {
                    final int bytes = value.getAllocationByteCount();
                    return bytes > 0 ? bytes : Math.max(1, value.getWidth() * value.getHeight() * 4);
                }
            };

    private GaugeRemoteViews() {}

    /** Evicts all cached circular gauge bitmaps. */
    public static void clearCache() {
        RING_CACHE.evictAll();
    }

    /** Current byte size of the process-wide circular gauge bitmap cache. */
    public static int cacheSizeBytes() {
        return RING_CACHE.size();
    }

    /** Renders (or fetches from the LRU cache) a circular gauge ring bitmap of bounded {@code sizePx}. */
    public static Bitmap renderCircularRing(
            GaugeModel model,
            int sizePx,
            int fallbackProgressArgb,
            int trackArgb) {
        if (model == null || sizePx <= 0) return null;
        final int clampedSize = Math.min(sizePx, MAX_RING_DIM_PX);
        final int strokePx = Math.max(2, Math.round(clampedSize * 0.11f));
        final int scaledStep = model.scaledProgress(PROGRESS_MAX);
        final int progressArgb = model.hasTint() ? Rgba.toArgb(model.tintRgba()) : fallbackProgressArgb;
        final boolean capacity = model.style().isCapacity();

        final RingCacheKey key = new RingCacheKey(scaledStep, capacity, progressArgb, trackArgb, clampedSize, strokePx);
        final Bitmap cached = RING_CACHE.get(key);
        if (cached != null && !cached.isRecycled()) {
            return cached;
        }

        final Bitmap bmp = Bitmap.createBitmap(clampedSize, clampedSize, Bitmap.Config.ARGB_8888);
        final Canvas canvas = new Canvas(bmp);
        final float inset = strokePx * 0.5f + 1f;
        final RectF oval = new RectF(inset, inset, clampedSize - inset, clampedSize - inset);

        final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        paint.setStyle(Paint.Style.STROKE);
        paint.setStrokeWidth(strokePx);
        paint.setStrokeCap(Paint.Cap.ROUND);

        final float startAngle = capacity ? -90f : 135f;
        final float maxSweep = capacity ? 360f : 270f;

        paint.setColor(trackArgb);
        canvas.drawArc(oval, startAngle, maxSweep, false, paint);

        final float sweep = maxSweep * (scaledStep / (float) PROGRESS_MAX);
        if (sweep > 0f) {
            paint.setColor(progressArgb);
            canvas.drawArc(oval, startAngle, sweep, false, paint);
        }

        RING_CACHE.put(key, bmp);
        return bmp;
    }

    /** Builds a {@link RemoteViews} for {@code model}, choosing linear or circular layout automatically. */
    public static RemoteViews build(Context context, GaugeModel model, int circularSizePx) {
        return build(context, model, circularSizePx, DEFAULT_PROGRESS_ARGB, DEFAULT_TRACK_ARGB);
    }

    /** Builds a {@link RemoteViews} for {@code model} with explicit circular ring fallback & track colors. */
    public static RemoteViews build(
            Context context,
            GaugeModel model,
            int circularSizePx,
            int fallbackProgressArgb,
            int trackArgb) {
        Objects.requireNonNull(context, "context");
        Objects.requireNonNull(model, "model");
        if (model.style().isLinear()) {
            return buildLinear(context, model);
        }
        return buildCircular(context, model, circularSizePx, fallbackProgressArgb, trackArgb);
    }

    private static RemoteViews buildLinear(Context context, GaugeModel model) {
        final RemoteViews views = new RemoteViews(context.getPackageName(), R.layout.nve_w_gauge_linear);
        final boolean hasLabel = !model.label().isEmpty();
        final boolean hasValue = !model.valueText().isEmpty();
        views.setViewVisibility(R.id.nve_w_gauge_header, (hasLabel || hasValue) ? View.VISIBLE : View.GONE);
        views.setViewVisibility(R.id.nve_w_gauge_label, hasLabel ? View.VISIBLE : View.GONE);
        if (hasLabel) {
            views.setTextViewText(R.id.nve_w_gauge_label, model.label());
        }
        views.setViewVisibility(R.id.nve_w_gauge_value, hasValue ? View.VISIBLE : View.GONE);
        if (hasValue) {
            views.setTextViewText(R.id.nve_w_gauge_value, model.valueText());
        }
        views.setProgressBar(R.id.nve_w_gauge_bar, PROGRESS_MAX, model.scaledProgress(PROGRESS_MAX), false);
        if (model.hasTint() && Build.VERSION.SDK_INT >= 31) {
            views.setColorStateList(
                    R.id.nve_w_gauge_bar,
                    "setProgressTintList",
                    ColorStateList.valueOf(Rgba.toArgb(model.tintRgba())));
        }
        return views;
    }

    private static RemoteViews buildCircular(
            Context context,
            GaugeModel model,
            int circularSizePx,
            int fallbackProgressArgb,
            int trackArgb) {
        final RemoteViews views = new RemoteViews(context.getPackageName(), R.layout.nve_w_gauge_circular);
        final Bitmap ring = renderCircularRing(model, Math.max(1, circularSizePx), fallbackProgressArgb, trackArgb);
        if (ring != null) {
            views.setImageViewBitmap(R.id.nve_w_gauge_ring, ring);
        }
        final boolean hasValue = !model.valueText().isEmpty();
        views.setViewVisibility(R.id.nve_w_gauge_value, hasValue ? View.VISIBLE : View.GONE);
        if (hasValue) {
            views.setTextViewText(R.id.nve_w_gauge_value, model.valueText());
        }
        final boolean hasLabel = !model.label().isEmpty();
        views.setViewVisibility(R.id.nve_w_gauge_label, hasLabel ? View.VISIBLE : View.GONE);
        if (hasLabel) {
            views.setTextViewText(R.id.nve_w_gauge_label, model.label());
        }
        return views;
    }

    private static final class RingCacheKey {
        final int scaledStep;
        final boolean capacity;
        final int progressArgb;
        final int trackArgb;
        final int sizePx;
        final int strokePx;

        RingCacheKey(int scaledStep, boolean capacity, int progressArgb, int trackArgb, int sizePx, int strokePx) {
            this.scaledStep = scaledStep;
            this.capacity = capacity;
            this.progressArgb = progressArgb;
            this.trackArgb = trackArgb;
            this.sizePx = sizePx;
            this.strokePx = strokePx;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof RingCacheKey)) return false;
            final RingCacheKey other = (RingCacheKey) o;
            return scaledStep == other.scaledStep
                    && capacity == other.capacity
                    && progressArgb == other.progressArgb
                    && trackArgb == other.trackArgb
                    && sizePx == other.sizePx
                    && strokePx == other.strokePx;
        }

        @Override
        public int hashCode() {
            return Objects.hash(scaledStep, capacity, progressArgb, trackArgb, sizePx, strokePx);
        }
    }
}
