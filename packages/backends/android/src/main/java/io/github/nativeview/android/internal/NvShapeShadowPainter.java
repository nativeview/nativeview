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

import java.util.Objects;

/**
 * Canvas painter for outer drop shadows and inset shadows across every {@link NvBoxOutline}
 * (scalar circular {@code border_radius}, G2 continuous squircles, and {@code Visual::border_shape}),
 * shared by {@link NvBoxPainter} for Android Views and Compose.
 *
 * <p>Concave-safe (never hardware elevation): each shadow is the resolved outline blurred with a
 * {@link BlurMaskFilter} and clipped to the area outside (outer) or inside (inset) the box. Per
 * entry, the resolved shadow path, its clip path, and its blur filter are cached for one geometry
 * key {@code (shadows, outline, origin, size, border)}, so steady frames resolve and allocate
 * nothing.
 *
 * <p>HWUI ignores {@link BlurMaskFilter} on hardware canvases before API 28, so there each blurred
 * shadow layer renders into a clipped software {@link Bitmap} (never mutating or recycling a bitmap
 * already recorded into the frame's hardware {@code DisplayList}). A software layer on the whole
 * view would instead clip outer shadows to the view bounds.
 */
public final class NvShapeShadowPainter {
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Paint bitmapPaint = new Paint(Paint.FILTER_BITMAP_FLAG);
    private final RectF bounds = new RectF();
    private final RectF tmpRect = new RectF();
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
    private NvBoxOutline keyOutline;
    private float keyLeft = Float.NaN, keyTop, keyW, keyH, keyBorder;

    private NvShadowMaskCache maskCache;
    private final RectF maskBounds = new RectF();
    private int alpha = 255;

    /** Test hook: {@code true} forces the API &lt; 28 software-blur path on any canvas. */
    static boolean forceSoftwareBlur;

    public NvShapeShadowPainter() {
        paint.setStyle(Paint.Style.FILL);
    }

    public void setMaskCache(NvShadowMaskCache cache) { this.maskCache = cache; }

    public void setAlpha(int alpha) { this.alpha = Math.max(0, Math.min(255, alpha)); }

    public void setColorFilter(ColorFilter cf) { paint.setColorFilter(cf); }

    /**
     * Paints the outer drop shadows of {@code shadows} (back to front) for the box at physical
     * {@code (left, top, w, h)} whose resolved outline is {@code outline} / {@code outerPath}.
     */
    public void paintOuter(
            Canvas canvas, NvBoxShadowsView shadows, NvBoxOutline outline, Path outerPath,
            float left, float top, float w, float h, float borderPx) {
        if (!hasVisible(shadows, false) || outline == null) return;
        final float density = outline.density;
        prepare(shadows, outline, left, top, w, h, borderPx);
        for (int i = shadows.shadowCount - 1; i >= 0; i--) {
            if (!isVisible(shadows, i, false)) continue;
            final float sigma = sigma(shadows.shadowBlurRadius(i), density);
            if (!resolved[i]) {
                resolved[i] = true;
                hasHole[i] = buildOuterPath(shadowPaths[i], outline,
                        left, top, w, h,
                        shadows.shadowOffsetX(i) * density,
                        shadows.shadowOffsetY(i) * density,
                        shadows.shadowSpreadRadius(i) * density);
                if (hasHole[i]) {
                    shadowPaths[i].computeBounds(bounds, true);
                    final float reach = sigma * 3f + 2f;
                    bounds.inset(-reach, -reach);
                    bounds.union(left, top, left + w, top + h);
                    subtractFromRect(clipPaths[i], bounds, outerPath);
                }
            }
            if (!hasHole[i]) continue;
            final Path clip = clipPaths[i];
            clip.computeBounds(bounds, false);
            if (sigma > 0f && maskCache != null && drawCachedOuterMask(
                    canvas, clip, shadowPaths[i], outline, shadows.shadowColor(i),
                    sigma, shadows.shadowSpreadRadius(i) * density)) {
                continue;
            }
            drawClipped(canvas, clip, shadowPaths[i], shadows.shadowColor(i), blurFor(i, sigma), bounds);
        }
    }

    private boolean drawCachedOuterMask(
            Canvas canvas, Path clip, Path shadowPath, NvBoxOutline outline,
            int rgba, float sigma, float spreadPx) {
        shadowPath.computeBounds(maskBounds, true);
        final NvShadowMaskCache.Entry entry = maskCache.acquire(
                maskBounds.width(), maskBounds.height(), outline.radiusPx, outline.continuous,
                sigma, spreadPx, outline.density, outline.shape, shadowPath);
        if (entry == null) return false;
        final int argb = Rgba.toArgb(rgba);
        paint.setColor(alpha == 255 ? argb : (argb & 0x00FFFFFF) | ((((argb >>> 24) * alpha) / 255) << 24));
        paint.setMaskFilter(null);
        final int saved = canvas.save();
        try {
            canvas.clipPath(clip);
            canvas.drawBitmap(entry.bitmap, maskBounds.left - entry.padPx, maskBounds.top - entry.padPx, paint);
        } finally {
            canvas.restoreToCount(saved);
        }
        return true;
    }

    /**
     * Paints the inset shadows of {@code shadows} inside {@code padPath} (the border-inset inner
     * path) for the box at physical {@code (left, top, w, h)}.
     */
    public void paintInset(
            Canvas canvas, NvBoxShadowsView shadows, NvBoxOutline outline, Path padPath,
            float left, float top, float w, float h, float borderPx) {
        if (!hasInset(shadows) || outline == null) return;
        final float density = outline.density;
        prepare(shadows, outline, left, top, w, h, borderPx);
        for (int i = shadows.shadowCount - 1; i >= 0; i--) {
            if (!isVisible(shadows, i, true)) continue;
            final float sigma = sigma(shadows.shadowBlurRadius(i), density);
            if (!resolved[i]) {
                resolved[i] = true;
                final Path hole = shadowPaths[i];
                hasHole[i] = buildInsetHolePath(hole, outline,
                        left, top, w, h, borderPx,
                        shadows.shadowOffsetX(i) * density,
                        shadows.shadowOffsetY(i) * density,
                        shadows.shadowSpreadRadius(i) * density);
                if (hasHole[i]) {
                    // Inset shadow = blurred "everything except the inset/offset hole".
                    hole.computeBounds(bounds, true);
                    bounds.union(left, top, left + w, top + h);
                    final float outset = sigma * 4f + 4f;
                    bounds.inset(-outset, -outset);
                    subtractFromRect(clipPaths[i], bounds, hole);
                }
            }
            // Without a hole the spread swallowed the padding box: it is filled solid.
            bounds.set(left, top, left + w, top + h);
            if (hasHole[i]) drawClipped(canvas, padPath, clipPaths[i], shadows.shadowColor(i), blurFor(i, sigma), bounds);
            else drawClipped(canvas, padPath, padPath, shadows.shadowColor(i), null, bounds);
        }
    }

    private boolean buildOuterPath(
            Path out, NvBoxOutline outline, float left, float top, float w, float h,
            float offsetXPx, float offsetYPx, float spreadPx) {
        if (outline.isShape()) {
            return NvBoxContour.shapePath(out, outline.shape,
                    left + offsetXPx, top + offsetYPx, w, h, -spreadPx, outline.density);
        }
        return buildScalarShadowPath(out, left, top, w, h, outline.radiusPx, outline.continuous,
                offsetXPx, offsetYPx, spreadPx);
    }

    private boolean buildInsetHolePath(
            Path out, NvBoxOutline outline, float left, float top, float w, float h, float borderPx,
            float offsetXPx, float offsetYPx, float spreadPx) {
        if (outline.isShape()) {
            return NvBoxContour.shapePath(out, outline.shape,
                    left + offsetXPx, top + offsetYPx, w, h, borderPx + spreadPx, outline.density);
        }
        final float innerW = w - 2f * borderPx, innerH = h - 2f * borderPx;
        if (!(innerW > 0f) || !(innerH > 0f)) return false;
        final float outerR = Math.min(outline.radiusPx, 0.5f * Math.min(w, h));
        final float innerR = Math.max(0f, outerR - borderPx);
        return buildScalarShadowPath(out, left + borderPx, top + borderPx, innerW, innerH, innerR,
                outline.continuous, offsetXPx, offsetYPx, -spreadPx);
    }

    /** CSS Backgrounds 3 §7.2 outer/inset scalar shadow geometry (Circular or G2 Continuous squircle). */
    private boolean buildScalarShadowPath(
            Path out, float x, float y, float w, float h, float baseRadiusPx, boolean continuous,
            float offsetXPx, float offsetYPx, float growPx) {
        final float sw = w + 2f * growPx, sh = h + 2f * growPx;
        if (!(sw > 0f) || !(sh > 0f)) {
            out.rewind();
            return false;
        }
        final float r = Math.min(Math.max(0f, baseRadiusPx), 0.5f * Math.min(w, h));
        float cornerGrow = growPx;
        if (growPx > 0f && r < growPx) {
            final float t = r / growPx - 1f;
            cornerGrow *= 1f + t * t * t;
        }
        final float sr = Math.min(Math.max(0f, r + cornerGrow), 0.5f * Math.min(sw, sh));
        final float sx = x + offsetXPx - growPx, sy = y + offsetYPx - growPx;
        if (continuous && sr > 0f) {
            NvBoxContour.continuousPath(out, sx, sy, sw, sh, sr);
            out.setFillType(Path.FillType.WINDING);
        } else {
            out.rewind();
            out.setFillType(Path.FillType.WINDING);
            tmpRect.set(sx, sy, sx + sw, sy + sh);
            if (sr > 0f) out.addRoundRect(tmpRect, sr, sr, Path.Direction.CW);
            else out.addRect(tmpRect, Path.Direction.CW);
        }
        return true;
    }

    /**
     * Writes {@code rect \ cut} into {@code out}, honoring {@code cut}'s own fill type
     * ({@link Path.FillType#WINDING} vs {@link Path.FillType#EVEN_ODD}) so self-intersecting
     * NonZero paths keep their filled center excluded from outer/inset shadow masks.
     */
    private static void subtractFromRect(Path out, RectF rect, Path cut) {
        out.rewind();
        if (cut.getFillType() == Path.FillType.WINDING) {
            out.setFillType(Path.FillType.WINDING);
            out.addRect(rect, Path.Direction.CW);
            if (out.op(cut, Path.Op.DIFFERENCE)) return;
            out.rewind();
        }
        out.setFillType(Path.FillType.EVEN_ODD);
        out.addRect(rect, Path.Direction.CW);
        out.addPath(cut);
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
    private void prepare(NvBoxShadowsView shadows, NvBoxOutline outline, float left, float top, float w, float h,
            float borderPx) {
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
        if (keyShadows == shadows && Objects.equals(keyOutline, outline) && keyLeft == left && keyTop == top
                && keyW == w && keyH == h && keyBorder == borderPx) {
            return;
        }
        keyShadows = shadows;
        keyOutline = outline;
        keyLeft = left; keyTop = top; keyW = w; keyH = h; keyBorder = borderPx;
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
        final Bitmap bmp = Bitmap.createBitmap(rw, rh, Bitmap.Config.ARGB_8888);
        final Canvas swCanvas = new Canvas(bmp);
        swCanvas.translate(-region.left, -region.top);
        paint.setMaskFilter(blur);
        swCanvas.drawPath(shape, paint);
        src.set(0, 0, rw, rh);
        canvas.drawBitmap(bmp, src, region, bitmapPaint);
    }
}
