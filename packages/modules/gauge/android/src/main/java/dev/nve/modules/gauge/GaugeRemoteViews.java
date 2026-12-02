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
        final float rawStroke = Math.max(2f, Math.round(clampedSize * 0.11f));
        final float strokePx = Math.min(rawStroke, Math.max(0.5f, clampedSize * 0.25f));
        final float inset = Math.min(strokePx * 0.5f + (clampedSize >= 8 ? 1f : 0f), clampedSize * 0.4f);
        final int scaledStep = model.scaledProgress(PROGRESS_MAX);
        final int progressArgb = model.hasTint() ? Rgba.toArgb(model.tintRgba()) : fallbackProgressArgb;
        final boolean capacity = model.style().isCapacity();

        final RingCacheKey key = new RingCacheKey(
                scaledStep, capacity, progressArgb, trackArgb, clampedSize, Float.floatToRawIntBits(strokePx));
        final Bitmap cached = RING_CACHE.get(key);
        if (cached != null && !cached.isRecycled()) {
            return cached;
        }

        final Bitmap bmp = Bitmap.createBitmap(clampedSize, clampedSize, Bitmap.Config.ARGB_8888);
        final Canvas canvas = new Canvas(bmp);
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
        return build(context, model, circularSizePx, DEFAULT_PROGRESS_ARGB, DEFAULT_TRACK_ARGB, false, 0);
    }

    /** Builds a {@link RemoteViews} for {@code model} with optional text ARGB color override. */
    public static RemoteViews build(
            Context context,
            GaugeModel model,
            int circularSizePx,
            boolean hasTextColor,
            int textColorArgb) {
        return build(
                context, model, circularSizePx, DEFAULT_PROGRESS_ARGB, DEFAULT_TRACK_ARGB, hasTextColor, textColorArgb);
    }

    /** Builds a {@link RemoteViews} for {@code model} with explicit circular ring fallback & track colors. */
    public static RemoteViews build(
            Context context,
            GaugeModel model,
            int circularSizePx,
            int fallbackProgressArgb,
            int trackArgb) {
        return build(context, model, circularSizePx, fallbackProgressArgb, trackArgb, false, 0);
    }

    /** Builds a {@link RemoteViews} for {@code model} with explicit ring colors and optional text ARGB override. */
    public static RemoteViews build(
            Context context,
            GaugeModel model,
            int circularSizePx,
            int fallbackProgressArgb,
            int trackArgb,
            boolean hasTextColor,
            int textColorArgb) {
        Objects.requireNonNull(context, "context");
        Objects.requireNonNull(model, "model");
        if (model.style().isLinear()) {
            return buildLinear(context, model, hasTextColor, textColorArgb);
        }
        return buildCircular(
                context, model, circularSizePx, fallbackProgressArgb, trackArgb, hasTextColor, textColorArgb);
    }

    private static RemoteViews buildLinear(
            Context context, GaugeModel model, boolean hasTextColor, int textColorArgb) {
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
        if (hasTextColor) {
            views.setTextColor(R.id.nve_w_gauge_label, textColorArgb);
            views.setTextColor(R.id.nve_w_gauge_value, textColorArgb);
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
            int trackArgb,
            boolean hasTextColor,
            int textColorArgb) {
        final RemoteViews views = new RemoteViews(context.getPackageName(), R.layout.nve_w_gauge_circular);
        final Bitmap ring = renderCircularRing(model, circularSizePx, fallbackProgressArgb, trackArgb);
        if (ring != null) {
            views.setImageViewBitmap(R.id.nve_w_gauge_ring, ring);
        } else {
            views.setViewVisibility(R.id.nve_w_gauge_ring, View.GONE);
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
        if (hasTextColor) {
            views.setTextColor(R.id.nve_w_gauge_value, textColorArgb);
            views.setTextColor(R.id.nve_w_gauge_label, textColorArgb);
        }
        return views;
    }

    private static final class RingCacheKey {
        final int scaledStep;
        final boolean capacity;
        final int progressArgb;
        final int trackArgb;
        final int sizePx;
        final int strokeBits;
        final int hash;

        RingCacheKey(int scaledStep, boolean capacity, int progressArgb, int trackArgb, int sizePx, int strokeBits) {
            this.scaledStep = scaledStep;
            this.capacity = capacity;
            this.progressArgb = progressArgb;
            this.trackArgb = trackArgb;
            this.sizePx = sizePx;
            this.strokeBits = strokeBits;
            int h = scaledStep;
            h = 31 * h + (capacity ? 1231 : 1237);
            h = 31 * h + progressArgb;
            h = 31 * h + trackArgb;
            h = 31 * h + sizePx;
            h = 31 * h + strokeBits;
            this.hash = h;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof RingCacheKey)) return false;
            final RingCacheKey other = (RingCacheKey) o;
            return hash == other.hash
                    && scaledStep == other.scaledStep
                    && capacity == other.capacity
                    && progressArgb == other.progressArgb
                    && trackArgb == other.trackArgb
                    && sizePx == other.sizePx
                    && strokeBits == other.strokeBits;
        }

        @Override
        public int hashCode() {
            return hash;
        }
    }
}
