package io.github.nativeview.modules.svg;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.util.LruCache;
import android.widget.RemoteViews;
import java.util.Objects;

/**
 * Zero-AndroidX Android {@link RemoteViews} renderer for {@link SvgModel}.
 *
 * <p>Rasterizes decoded vector shapes onto a bounded-dimension {@link Bitmap} backed by an
 * {@link LruCache} keyed by {@code (contentHash, hasTint, tintRgba, mirror, widthPx, heightPx)},
 * preventing Android's {@code 1.5 * screen * 4} Binder bitmap IPC limit from ever being exceeded.
 */
public final class SvgRemoteViews {
    /** Hard per-axis bitmap dimension cap in pixels so widget IPC payloads stay strictly bounded. */
    public static final int MAX_BITMAP_DIM_PX = 256;

    /** Default LRU cache budget (2 MiB of ARGB_8888 bitmaps). */
    public static final int DEFAULT_CACHE_MAX_BYTES = 2 * 1024 * 1024;

    private static final LruCache<CacheKey, Bitmap> BITMAP_CACHE =
            new LruCache<CacheKey, Bitmap>(DEFAULT_CACHE_MAX_BYTES) {
                @Override
                protected int sizeOf(CacheKey key, Bitmap value) {
                    final int bytes = value.getAllocationByteCount();
                    return bytes > 0 ? bytes : Math.max(1, value.getWidth() * value.getHeight() * 4);
                }
            };

    private SvgRemoteViews() {}

    /** Evicts all cached SVG bitmaps (useful on low-memory trim callbacks and in tests). */
    public static void clearCache() {
        BITMAP_CACHE.evictAll();
    }

    /** Current byte footprint of the process-wide SVG bitmap cache. */
    public static int cacheSizeBytes() {
        return BITMAP_CACHE.size();
    }

    /**
     * Clamps {@code (reqWidthPx, reqHeightPx)} into {@code [1, maxDimPx]} while preserving aspect
     * ratio; returns {@code null} when either requested dimension or {@code maxDimPx} is {@code <= 0}.
     */
    public static int[] clampDimensions(int reqWidthPx, int reqHeightPx, int maxDimPx) {
        if (reqWidthPx <= 0 || reqHeightPx <= 0 || maxDimPx <= 0) return null;
        if (reqWidthPx <= maxDimPx && reqHeightPx <= maxDimPx) {
            return new int[] {reqWidthPx, reqHeightPx};
        }
        final double scale = Math.min((double) maxDimPx / reqWidthPx, (double) maxDimPx / reqHeightPx);
        final int w = Math.max(1, Math.min(maxDimPx, (int) Math.round(reqWidthPx * scale)));
        final int h = Math.max(1, Math.min(maxDimPx, (int) Math.round(reqHeightPx * scale)));
        return new int[] {w, h};
    }

    /** Converts dp to clamped pixel dimensions at {@code density} and renders (or retrieves cached) bitmap. */
    public static Bitmap renderBitmapDp(
            SvgModel model,
            float widthDp,
            float heightDp,
            float density,
            boolean isRtl) {
        if (model == null
                || !Float.isFinite(widthDp)
                || !Float.isFinite(heightDp)
                || !Float.isFinite(density)
                || widthDp <= 0f
                || heightDp <= 0f
                || density <= 0f) {
            return null;
        }
        final double rawW = (double) widthDp * (double) density;
        final double rawH = (double) heightDp * (double) density;
        if (!Double.isFinite(rawW) || !Double.isFinite(rawH) || rawW <= 0.0 || rawH <= 0.0) {
            return null;
        }
        final int wPx;
        final int hPx;
        if (rawW <= MAX_BITMAP_DIM_PX && rawH <= MAX_BITMAP_DIM_PX) {
            wPx = Math.max(1, Math.min(MAX_BITMAP_DIM_PX, (int) Math.round(rawW)));
            hPx = Math.max(1, Math.min(MAX_BITMAP_DIM_PX, (int) Math.round(rawH)));
        } else {
            final double scale = Math.min((double) MAX_BITMAP_DIM_PX / rawW, (double) MAX_BITMAP_DIM_PX / rawH);
            wPx = Math.max(1, Math.min(MAX_BITMAP_DIM_PX, (int) Math.round(rawW * scale)));
            hPx = Math.max(1, Math.min(MAX_BITMAP_DIM_PX, (int) Math.round(rawH * scale)));
        }
        return renderBitmap(model, wPx, hPx, isRtl);
    }

    /** Renders {@code model} into a bounded, LRU-cached {@link Bitmap}; returns {@code null} if undrawable. */
    public static Bitmap renderBitmap(SvgModel model, int widthPx, int heightPx, boolean isRtl) {
        if (model == null) return null;
        final int[] dims = clampDimensions(widthPx, heightPx, MAX_BITMAP_DIM_PX);
        if (dims == null) return null;
        final int w = dims[0];
        final int h = dims[1];
        final float[] transform = new float[3];
        if (!model.viewBox().aspectFitTransform(w, h, transform)) return null;

        final boolean effectiveMirror = model.mirrorDirectional() && isRtl;
        final boolean keyHasTint = model.hasCurrentColor() && model.hasTint();
        final int keyTintRgba = keyHasTint ? model.tintRgba() : 0;
        final CacheKey key = new CacheKey(
                model.contentHash(),
                keyHasTint,
                keyTintRgba,
                effectiveMirror,
                w,
                h);
        final Bitmap cached = BITMAP_CACHE.get(key);
        if (cached != null && !cached.isRecycled()) {
            return cached;
        }

        final Bitmap bitmap = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        drawModel(model, new Canvas(bitmap), w, transform, effectiveMirror);
        BITMAP_CACHE.put(key, bitmap);
        return bitmap;
    }

    /** Builds a standalone {@link RemoteViews} ({@code R.layout.nv_w_svg_image}) displaying {@code model}. */
    public static RemoteViews build(
            Context context,
            SvgModel model,
            int widthPx,
            int heightPx,
            boolean isRtl,
            CharSequence contentDescription) {
        Objects.requireNonNull(context, "context");
        final RemoteViews views = new RemoteViews(context.getPackageName(), R.layout.nv_w_svg_image);
        bind(views, R.id.nv_w_svg_image, model, widthPx, heightPx, isRtl, contentDescription);
        return views;
    }

    /** Binds a rasterized {@link SvgModel} into an existing {@code ImageView} id on {@code views}. */
    public static boolean bind(
            RemoteViews views,
            int imageViewId,
            SvgModel model,
            int widthPx,
            int heightPx,
            boolean isRtl,
            CharSequence contentDescription) {
        Objects.requireNonNull(views, "views");
        if (contentDescription != null) {
            views.setContentDescription(imageViewId, contentDescription);
        }
        final Bitmap bitmap = renderBitmap(model, widthPx, heightPx, isRtl);
        if (bitmap == null) return false;
        views.setImageViewBitmap(imageViewId, bitmap);
        return true;
    }

    private static void drawModel(SvgModel model, Canvas canvas, int widthPx, float[] transform, boolean mirror) {
        canvas.save();
        if (mirror) {
            canvas.scale(-1f, 1f, widthPx * 0.5f, 0f);
        }
        canvas.translate(transform[1], transform[2]);
        canvas.scale(transform[0], transform[0]);

        final Path path = new Path();
        final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        paint.setStrokeCap(Paint.Cap.ROUND);
        paint.setStrokeJoin(Paint.Join.ROUND);

        for (SvgModel.Shape shape : model.shapes()) {
            if (!buildShapePath(shape, path)) continue;
            final SvgModel.Paint fill = shape.fill();
            if (fill != null) {
                final int argb = fill.resolveArgb(model.hasTint(), model.tintRgba());
                if ((argb >>> 24) != 0) {
                    path.setFillType(shape.fillRule() == SvgModel.FillRule.EVEN_ODD
                            ? Path.FillType.EVEN_ODD
                            : Path.FillType.WINDING);
                    paint.setStyle(Paint.Style.FILL);
                    paint.setColor(argb);
                    canvas.drawPath(path, paint);
                }
            }
            final SvgModel.Paint stroke = shape.stroke();
            if (stroke != null && Float.isFinite(shape.strokeWidth()) && shape.strokeWidth() > 0f) {
                final int argb = stroke.resolveArgb(model.hasTint(), model.tintRgba());
                if ((argb >>> 24) != 0) {
                    paint.setStyle(Paint.Style.STROKE);
                    paint.setStrokeWidth(shape.strokeWidth());
                    paint.setColor(argb);
                    canvas.drawPath(path, paint);
                }
            }
        }
        canvas.restore();
    }

    private static boolean buildShapePath(SvgModel.Shape shape, Path path) {
        path.reset();
        boolean hasPath = false;
        boolean open = false;
        float startX = 0f;
        float startY = 0f;
        float curX = 0f;
        float curY = 0f;

        for (SvgModel.PathCommand cmd : shape.commands()) {
            switch (cmd.kind) {
                case MOVE_TO:
                    path.moveTo(cmd.x, cmd.y);
                    hasPath = true;
                    open = true;
                    startX = curX = cmd.x;
                    startY = curY = cmd.y;
                    break;
                case LINE_TO:
                    if (!open) {
                        path.moveTo(curX, curY);
                        startX = curX;
                        startY = curY;
                        open = true;
                    }
                    path.lineTo(cmd.x, cmd.y);
                    hasPath = true;
                    curX = cmd.x;
                    curY = cmd.y;
                    break;
                case QUAD_TO:
                    if (!open) {
                        path.moveTo(curX, curY);
                        startX = curX;
                        startY = curY;
                        open = true;
                    }
                    path.quadTo(cmd.x1, cmd.y1, cmd.x, cmd.y);
                    hasPath = true;
                    curX = cmd.x;
                    curY = cmd.y;
                    break;
                case CUBIC_TO:
                    if (!open) {
                        path.moveTo(curX, curY);
                        startX = curX;
                        startY = curY;
                        open = true;
                    }
                    path.cubicTo(cmd.x1, cmd.y1, cmd.x2, cmd.y2, cmd.x, cmd.y);
                    hasPath = true;
                    curX = cmd.x;
                    curY = cmd.y;
                    break;
                case CLOSE:
                    if (open) {
                        path.close();
                        open = false;
                        curX = startX;
                        curY = startY;
                    }
                    break;
            }
        }
        return hasPath;
    }

    private static final class CacheKey {
        final long contentHash;
        final boolean hasTint;
        final int tintRgba;
        final boolean mirror;
        final int widthPx;
        final int heightPx;
        final int hash;

        CacheKey(long contentHash, boolean hasTint, int tintRgba, boolean mirror, int widthPx, int heightPx) {
            this.contentHash = contentHash;
            this.hasTint = hasTint;
            this.tintRgba = hasTint ? tintRgba : 0;
            this.mirror = mirror;
            this.widthPx = widthPx;
            this.heightPx = heightPx;
            int h = Long.hashCode(contentHash);
            h = 31 * h + (hasTint ? 1231 : 1237);
            h = 31 * h + this.tintRgba;
            h = 31 * h + (mirror ? 1231 : 1237);
            h = 31 * h + widthPx;
            h = 31 * h + heightPx;
            this.hash = h;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof CacheKey)) return false;
            final CacheKey other = (CacheKey) o;
            return hash == other.hash
                    && contentHash == other.contentHash
                    && hasTint == other.hasTint
                    && tintRgba == other.tintRgba
                    && mirror == other.mirror
                    && widthPx == other.widthPx
                    && heightPx == other.heightPx;
        }

        @Override
        public int hashCode() {
            return hash;
        }
    }
}
