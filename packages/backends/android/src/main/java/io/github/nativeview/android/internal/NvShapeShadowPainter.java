package io.github.nativeview.android.internal;

import android.graphics.Bitmap;
import android.graphics.BlurMaskFilter;
import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import android.graphics.RectF;
import android.os.Build;

import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvBoxShadowsView;

/**
 * Canvas painter for {@code Visual::border_shape} outer drop shadows and inset shadows, shared by
 * the Android View drawable ({@link NvBoxShapeDrawable}) and the Compose backend.
 *
 * <p>Concave-safe (never hardware elevation): each shadow is the resolved shape blurred with a
 * {@link BlurMaskFilter} and clipped to the area outside (outer) or inside (inset) the box. Per
 * entry, the resolved shadow path, its clip path, and its blur filter are cached for one geometry
 * key {@code (shadows, shape, origin, size, border, density)}, so steady frames resolve and
 * allocate nothing.
 *
 * <p>HWUI ignores {@link BlurMaskFilter} on hardware canvases before API 28, so there the blurred
 * shape renders into one reusable software {@link Bitmap} (bounded by the canvas clip) that is then
 * drawn through the clip. A software layer on the whole view would instead clip outer shadows to
 * the view bounds.
 */
public final class NvShapeShadowPainter {
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint bitmapPaint = new Paint(Paint.FILTER_BITMAP_FLAG);
    private final RectF bounds = new RectF();
    private final Rect region = new Rect();
    private final Rect clipBounds = new Rect();
    private final Rect src = new Rect();

    private Path[] shadowPaths = new Path[0];
    private Path[] clipPaths = new Path[0];
    private boolean[] hasHole = new boolean[0];
    private boolean[] resolved = new boolean[0];
    private BlurMaskFilter[] blurs = new BlurMaskFilter[0];
    private float[] blurSigmas = new float[0];

    private NvBoxShadowsView keyShadows;
    private byte[] keyShape;
    private float keyLeft = Float.NaN, keyTop, keyW, keyH, keyBorder, keyDensity;

    private Bitmap swBitmap;
    private Canvas swCanvas;
    private int alpha = 255;

    /** Test hook: {@code true} forces the API &lt; 28 software-blur path on any canvas. */
    static boolean forceSoftwareBlur;

    public NvShapeShadowPainter() {
        paint.setStyle(Paint.Style.FILL);
    }

    public void setAlpha(int alpha) { this.alpha = Math.max(0, Math.min(255, alpha)); }

    public void setColorFilter(ColorFilter cf) { paint.setColorFilter(cf); }

    /**
     * Paints the outer drop shadows of {@code shadows} (back to front) for the box at physical
     * {@code (left, top, w, h)} whose resolved outline is {@code outerPath}.
     */
    public void paintOuter(
            Canvas canvas, NvBoxShadowsView shadows, byte[] shapeBytes, Path outerPath,
            float left, float top, float w, float h, float borderPx, float density) {
        if (!hasVisible(shadows, false) || shapeBytes == null) return;
        prepare(shadows, shapeBytes, left, top, w, h, borderPx, density);
        for (int i = shadows.shadowCount - 1; i >= 0; i--) {
            if (!isVisible(shadows, i, false)) continue;
            final float sigma = sigma(shadows.shadowBlurRadius(i), density);
            if (!resolved[i]) {
                resolved[i] = true;
                hasHole[i] = NvBoxShapeDrawable.buildPath(shadowPaths[i], shapeBytes,
                        left + shadows.shadowOffsetX(i) * density, top + shadows.shadowOffsetY(i) * density, w, h, -shadows.shadowSpreadRadius(i) * density, density);
                if (hasHole[i]) {
                    shadowPaths[i].computeBounds(bounds, true);
                    final float reach = sigma * 3f + 2f;
                    bounds.inset(-reach, -reach);
                    bounds.union(left, top, left + w, top + h);
                    final Path clip = clipPaths[i];
                    clip.rewind();
                    clip.setFillType(Path.FillType.EVEN_ODD);
                    clip.addRect(bounds, Path.Direction.CW);
                    clip.addPath(outerPath);
                }
            }
            if (!hasHole[i]) continue;
            final Path clip = clipPaths[i];
            clip.computeBounds(bounds, false);
            drawClipped(canvas, clip, shadowPaths[i], shadows.shadowColor(i), blurFor(i, sigma), bounds);
        }
    }

    /**
     * Paints the inset shadows of {@code shadows} inside {@code padPath} (the border-inset inner
     * path) for the box at physical {@code (left, top, w, h)}.
     */
    public void paintInset(
            Canvas canvas, NvBoxShadowsView shadows, byte[] shapeBytes, Path padPath,
            float left, float top, float w, float h, float borderPx, float density) {
        if (!hasInset(shadows) || shapeBytes == null) return;
        prepare(shadows, shapeBytes, left, top, w, h, borderPx, density);
        for (int i = shadows.shadowCount - 1; i >= 0; i--) {
            if (!isVisible(shadows, i, true)) continue;
            final float sigma = sigma(shadows.shadowBlurRadius(i), density);
            if (!resolved[i]) {
                resolved[i] = true;
                final Path hole = shadowPaths[i];
                hasHole[i] = NvBoxShapeDrawable.buildPath(hole, shapeBytes, left + shadows.shadowOffsetX(i) * density,
                        top + shadows.shadowOffsetY(i) * density, w, h, borderPx + shadows.shadowSpreadRadius(i) * density, density);
                if (hasHole[i]) {
                    // Inset shadow = blurred "everything except the inset/offset hole".
                    hole.computeBounds(bounds, true);
                    bounds.union(left, top, left + w, top + h);
                    final float outset = sigma * 4f + 4f;
                    bounds.inset(-outset, -outset);
                    final Path ring = clipPaths[i];
                    ring.rewind();
                    ring.setFillType(Path.FillType.EVEN_ODD);
                    ring.addRect(bounds, Path.Direction.CW);
                    ring.addPath(hole);
                }
            }
            // Without a hole the spread swallowed the padding box: it is filled solid.
            bounds.set(left, top, left + w, top + h);
            if (hasHole[i]) drawClipped(canvas, padPath, clipPaths[i], shadows.shadowColor(i), blurFor(i, sigma), bounds);
            else drawClipped(canvas, padPath, padPath, shadows.shadowColor(i), null, bounds);
        }
    }

    /** CSS Backgrounds 3: the blur radius is twice the standard deviation. */
    private static float sigma(float blurRadius, float density) {
        final float blurPx = blurRadius * density;
        return blurPx > 0.5f ? blurPx * 0.5f : 0f;
    }

    private static boolean isVisible(NvBoxShadowsView shadows, int i, boolean inset) {
        return shadows.shadowInset(i) == inset && Rgba.a(shadows.shadowColor(i)) != 0;
    }

    private static boolean hasVisible(NvBoxShadowsView shadows, boolean inset) {
        if (shadows == null) return false;
        for (int i = 0; i < shadows.shadowCount; i++) {
            if (isVisible(shadows, i, inset)) return true;
        }
        return false;
    }

    /** Whether {@code shadows} (may be {@code null}) paints anything inside the box. */
    public static boolean hasInset(NvBoxShadowsView shadows) {
        return hasVisible(shadows, true);
    }

    /** Invalidates every per-entry cache unless the geometry key is unchanged. */
    private void prepare(NvBoxShadowsView shadows, byte[] shapeBytes, float left, float top, float w, float h,
            float borderPx, float density) {
        final int n = shadows.shadowCount;
        if (shadowPaths.length < n) {
            final Path[] sp = new Path[n];
            final Path[] cp = new Path[n];
            System.arraycopy(shadowPaths, 0, sp, 0, shadowPaths.length);
            System.arraycopy(clipPaths, 0, cp, 0, clipPaths.length);
            for (int i = shadowPaths.length; i < n; i++) { sp[i] = new Path(); cp[i] = new Path(); }
            shadowPaths = sp;
            clipPaths = cp;
            hasHole = new boolean[n];
            resolved = new boolean[n];
            blurs = new BlurMaskFilter[n];
            blurSigmas = new float[n];
            keyShadows = null;
        }
        if (keyShadows == shadows && keyShape == shapeBytes && keyLeft == left && keyTop == top
                && keyW == w && keyH == h && keyBorder == borderPx && keyDensity == density) {
            return;
        }
        keyShadows = shadows;
        keyShape = shapeBytes;
        keyLeft = left; keyTop = top; keyW = w; keyH = h; keyBorder = borderPx; keyDensity = density;
        java.util.Arrays.fill(resolved, false);
    }

    private BlurMaskFilter blurFor(int i, float sigma) {
        if (!(sigma > 0f)) return null;
        if (blurs[i] == null || Float.floatToRawIntBits(blurSigmas[i]) != Float.floatToRawIntBits(sigma)) {
            blurs[i] = new BlurMaskFilter(sigma, BlurMaskFilter.Blur.NORMAL);
            blurSigmas[i] = sigma;
        }
        return blurs[i];
    }

    private static boolean needsSoftwareBlur(Canvas canvas) {
        return forceSoftwareBlur
                || (Build.VERSION.SDK_INT < Build.VERSION_CODES.P && canvas.isHardwareAccelerated());
    }

    /** Draws {@code shape} in {@code rgba} blurred by {@code blur} through {@code clip}; {@code area} bounds the ink. */
    private void drawClipped(Canvas canvas, Path clip, Path shape, int rgba, BlurMaskFilter blur, RectF area) {
        final int argb = Rgba.toArgb(rgba);
        paint.setColor(alpha == 255 ? argb : (argb & 0x00FFFFFF) | ((((argb >>> 24) * alpha) / 255) << 24));
        final int saved = canvas.save();
        try {
            canvas.clipPath(clip);
            if (blur == null || !needsSoftwareBlur(canvas)) {
                paint.setMaskFilter(blur);
                canvas.drawPath(shape, paint);
            } else {
                drawSoftwareBlurred(canvas, shape, blur, area);
            }
        } finally {
            paint.setMaskFilter(null);
            canvas.restoreToCount(saved);
        }
    }

    private void drawSoftwareBlurred(Canvas canvas, Path shape, BlurMaskFilter blur, RectF area) {
        area.roundOut(region);
        if (!canvas.getClipBounds(clipBounds) || !region.intersect(clipBounds)) return;
        final int rw = region.width(), rh = region.height();
        if (rw <= 0 || rh <= 0) return;
        if (swBitmap == null || swBitmap.getWidth() < rw || swBitmap.getHeight() < rh) {
            final int bw = Math.max(rw, swBitmap != null ? swBitmap.getWidth() : 0);
            final int bh = Math.max(rh, swBitmap != null ? swBitmap.getHeight() : 0);
            if (swBitmap != null) swBitmap.recycle();
            swBitmap = Bitmap.createBitmap(bw, bh, Bitmap.Config.ARGB_8888);
            swCanvas = new Canvas(swBitmap);
        } else {
            swBitmap.eraseColor(0);
        }
        final int saved = swCanvas.save();
        try {
            swCanvas.translate(-region.left, -region.top);
            paint.setMaskFilter(blur);
            swCanvas.drawPath(shape, paint);
        } finally {
            swCanvas.restoreToCount(saved);
        }
        src.set(0, 0, rw, rh);
        canvas.drawBitmap(swBitmap, src, region, bitmapPaint);
    }
}
