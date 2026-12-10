package io.github.nativeview.android.internal;

import android.graphics.BlurMaskFilter;
import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.LinearGradient;
import android.graphics.Matrix;
import android.graphics.Outline;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.graphics.RadialGradient;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.drawable.Drawable;
import android.os.Build;

import io.github.nativeview.host.BackgroundFill;
import io.github.nativeview.host.BoxShadows;
import io.github.nativeview.host.BoxShapeNative;
import io.github.nativeview.host.Rgba;

import java.util.Arrays;
import java.util.Objects;

/**
 * Drawable rendering unified {@code Visual::border_shape} boxes: Canvas-blurred outer drop shadows
 * (concave-safe, never hardware {@code Outline.setPath}), solid / wide-gamut / gradient fills,
 * inset shadows, and concave-safe {@code clipPath + 2w} inner borders.
 */
public final class NvBoxShapeDrawable extends Drawable {
    private static final class PathBuilderSink implements BoxShapeNative.PathSink {
        Path target;
        @Override public void moveTo(float x, float y) { target.moveTo(x, y); }
        @Override public void lineTo(float x, float y) { target.lineTo(x, y); }
        @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) {
            target.cubicTo(c1x, c1y, c2x, c2y, x, y);
        }
        @Override public void close() { target.close(); }
    }

    private static final ThreadLocal<PathBuilderSink> PATH_SINK = ThreadLocal.withInitial(PathBuilderSink::new);

    /** Resolves flat {@code nv.res.box_shape} bytes into {@code out} at physical pixels {@code (oxPx, oyPx, wPx, hPx)}. */
    public static boolean buildPath(
            Path out, byte[] shapeBytes,
            float oxPx, float oyPx, float wPx, float hPx, float insetPx, float density) {
        out.rewind();
        out.setFillType(Path.FillType.EVEN_ODD);
        if (shapeBytes == null || !(wPx > 0f) || !(hPx > 0f) || !Float.isFinite(density) || !(density > 0f)) {
            return false;
        }
        final PathBuilderSink sink = PATH_SINK.get();
        final Path prev = sink.target;
        sink.target = out;
        try {
            final boolean ok = BoxShapeNative.resolveScaled(shapeBytes, oxPx, oyPx, wPx, hPx, insetPx, density, sink);
            if (!ok) out.rewind();
            return ok;
        } finally {
            sink.target = prev;
        }
    }

    /** Paints a concave-safe inner border via {@code clipPath(outerPath)} + {@code 2 * borderWidthPx} round-join stroke. */
    public static void drawInnerBorder(Canvas canvas, Path outerPath, Paint strokePaint, int borderArgb, float borderWidthPx) {
        if (borderWidthPx <= 0f || (borderArgb >>> 24) == 0 || outerPath.isEmpty()) return;
        strokePaint.setColor(borderArgb);
        strokePaint.setStyle(Paint.Style.STROKE);
        strokePaint.setStrokeJoin(Paint.Join.ROUND);
        strokePaint.setStrokeCap(Paint.Cap.ROUND);
        strokePaint.setStrokeWidth(borderWidthPx * 2f);
        final int saved = canvas.save();
        try {
            canvas.clipPath(outerPath);
            canvas.drawPath(outerPath, strokePaint);
        } finally {
            canvas.restoreToCount(saved);
        }
    }

    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint shadowPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path outerPath = new Path();
    private final Path innerPath = new Path();
    private final Path shadowPath = new Path();
    private final Path clipPath = new Path();
    private final RectF scratchBounds = new RectF();
    private final float[] gradGeom = new float[4];
    private final Matrix gradMatrix = new Matrix();

    private byte[] shapeBytes;
    private BackgroundFill bgFill;
    private int bgArgb;
    private long bgWideColor;
    private boolean hasWideFill;
    private int borderArgb;
    private float borderPx;
    private BoxShadows shadows;
    private float density = 1f;

    private float builtW = -1f, builtH = -1f;
    private int builtLeft = Integer.MIN_VALUE, builtTop = Integer.MIN_VALUE;
    private boolean hasOuterPath, hasInnerPath, innerPathBuilt;
    private Shader cachedShader;
    private float cachedShaderW = -1f, cachedShaderH = -1f;
    private int cachedShaderLeft = Integer.MIN_VALUE, cachedShaderTop = Integer.MIN_VALUE;
    private BlurMaskFilter cachedBlur;
    private float cachedBlurSigma = -1f;

    public NvBoxShapeDrawable() {
        fillPaint.setStyle(Paint.Style.FILL);
        strokePaint.setStyle(Paint.Style.STROKE);
        strokePaint.setStrokeJoin(Paint.Join.ROUND);
        strokePaint.setStrokeCap(Paint.Cap.ROUND);
        shadowPaint.setStyle(Paint.Style.FILL);
    }

    public byte[] getShapeBytes() { return shapeBytes; }

    public void update(
            byte[] shapeBytes,
            BackgroundFill fill,
            int bgArgb,
            long bgWideColor,
            boolean hasWideFill,
            int borderArgb,
            float borderPx,
            BoxShadows shadows,
            float density) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        final float bw = Float.isFinite(borderPx) && borderPx > 0f ? borderPx : 0f;
        if (Arrays.equals(this.shapeBytes, shapeBytes)
                && Objects.equals(this.bgFill, fill)
                && this.bgArgb == bgArgb
                && this.hasWideFill == hasWideFill
                && (!hasWideFill || this.bgWideColor == bgWideColor)
                && this.borderArgb == borderArgb
                && Float.floatToRawIntBits(this.borderPx) == Float.floatToRawIntBits(bw)
                && Objects.equals(this.shadows, shadows)
                && Float.floatToRawIntBits(this.density) == Float.floatToRawIntBits(d)) {
            return;
        }
        this.shapeBytes = shapeBytes;
        this.bgFill = fill;
        this.bgArgb = bgArgb;
        this.bgWideColor = bgWideColor;
        this.hasWideFill = hasWideFill;
        this.borderArgb = borderArgb;
        this.borderPx = bw;
        this.shadows = shadows;
        this.density = d;
        builtW = -1f;
        cachedShader = null;
        cachedShaderW = -1f;
        invalidateSelf();
    }

    @Override
    public void getOutline(Outline outline) {
        // Concave paths throw or fail in HWUI elevation on API < 30; outer shadows paint on Canvas
        // via BlurMaskFilter instead of hardware elevation.
        outline.setEmpty();
    }

    private BlurMaskFilter blurFor(float sigma) {
        if (!(sigma > 0f)) return null;
        if (cachedBlur == null || Float.floatToRawIntBits(cachedBlurSigma) != Float.floatToRawIntBits(sigma)) {
            cachedBlur = new BlurMaskFilter(sigma, BlurMaskFilter.Blur.NORMAL);
            cachedBlurSigma = sigma;
        }
        return cachedBlur;
    }

    private void ensureOuterPath(Rect b, float w, float h) {
        if (builtW == w && builtH == h && builtLeft == b.left && builtTop == b.top) return;
        hasOuterPath = buildPath(outerPath, shapeBytes, b.left, b.top, w, h, 0f, density);
        innerPathBuilt = false;
        hasInnerPath = false;
        builtW = w;
        builtH = h;
        builtLeft = b.left;
        builtTop = b.top;
    }

    private boolean ensureInnerPath(Rect b, float w, float h) {
        if (!innerPathBuilt) {
            hasInnerPath = borderPx > 0f
                    ? buildPath(innerPath, shapeBytes, b.left, b.top, w, h, borderPx, density)
                    : hasOuterPath;
            innerPathBuilt = true;
        }
        return hasInnerPath;
    }

    private Path activeInnerPath() { return borderPx > 0f ? innerPath : outerPath; }

    private void paintOuterShadows(Canvas canvas, Rect b, float w, float h) {
        if (shadows == null || !shadows.hasOuter) return;
        for (int i = shadows.count() - 1; i >= 0; i--) {
            final BoxShadows.Entry e = shadows.get(i);
            if (e.inset || Rgba.a(e.rgba) == 0) continue;
            final float oxPx = e.offsetX * density;
            final float oyPx = e.offsetY * density;
            final float spreadPx = e.spreadRadius * density;
            final float blurPx = e.blurRadius * density;
            final float sigma = blurPx > 0.5f ? blurPx * BoxShadows.SIGMA_PER_BLUR : 0f;
            if (!buildPath(shadowPath, shapeBytes, b.left + oxPx, b.top + oyPx, w, h, -spreadPx, density)) continue;
            shadowPath.computeBounds(scratchBounds, true);
            final float reach = sigma * 3f + 2f;
            scratchBounds.inset(-reach, -reach);
            scratchBounds.union(b.left, b.top, b.right, b.bottom);
            clipPath.rewind();
            clipPath.setFillType(Path.FillType.EVEN_ODD);
            clipPath.addRect(scratchBounds, Path.Direction.CW);
            clipPath.addPath(outerPath);
            shadowPaint.setColor(Rgba.toArgb(e.rgba));
            shadowPaint.setMaskFilter(blurFor(sigma));
            final int saved = canvas.save();
            try {
                canvas.clipPath(clipPath);
                canvas.drawPath(shadowPath, shadowPaint);
            } finally {
                shadowPaint.setMaskFilter(null);
                canvas.restoreToCount(saved);
            }
        }
    }

    private void paintFill(Canvas canvas, Rect b, float w, float h) {
        if (bgFill != null && bgFill.isGradient()) {
            final int stops = bgFill.stopCount();
            if (stops <= 0) return;
            if (stops == 1) {
                final int c = bgFill.stopRgba(0);
                if (Rgba.a(c) == 0) return;
                fillPaint.setShader(null);
                fillPaint.setColor(Rgba.toArgb(c));
                canvas.drawPath(outerPath, fillPaint);
                return;
            }
            if (cachedShader == null || cachedShaderW != w || cachedShaderH != h
                    || cachedShaderLeft != b.left || cachedShaderTop != b.top) {
                cachedShader = buildGradientShader(bgFill, b.left, b.top, w, h);
                cachedShaderW = w;
                cachedShaderH = h;
                cachedShaderLeft = b.left;
                cachedShaderTop = b.top;
            }
            if (cachedShader != null) {
                fillPaint.setColor(0xFFFFFFFF);
                fillPaint.setShader(cachedShader);
                canvas.drawPath(outerPath, fillPaint);
                fillPaint.setShader(null);
            } else if (bgFill.isRadial()) {
                final int c = bgFill.stopRgba(stops - 1);
                if (Rgba.a(c) != 0) {
                    fillPaint.setShader(null);
                    fillPaint.setColor(Rgba.toArgb(c));
                    canvas.drawPath(outerPath, fillPaint);
                }
            }
            return;
        }
        if (hasWideFill || (bgArgb >>> 24) != 0) {
            fillPaint.setShader(null);
            if (hasWideFill && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                fillPaint.setColor(bgWideColor);
            } else {
                fillPaint.setColor(bgArgb);
            }
            canvas.drawPath(outerPath, fillPaint);
        }
    }

    private Shader buildGradientShader(BackgroundFill fill, float x, float y, float w, float h) {
        final int[] colors = fill.stopArgbsCopy();
        final float[] positions = fill.stopOffsetsCopy();
        if (fill.isLinear()) {
            fill.linearEndpoints(x, y, w, h, gradGeom);
            return new LinearGradient(
                    gradGeom[0], gradGeom[1], gradGeom[2], gradGeom[3], colors, positions, Shader.TileMode.CLAMP);
        }
        fill.radialGeometry(x, y, w, h, gradGeom);
        final float cx = gradGeom[0], cy = gradGeom[1], rx = gradGeom[2], ry = gradGeom[3];
        if (rx <= 1e-6f || ry <= 1e-6f) return null;
        final float r = Math.max(rx, ry);
        final RadialGradient grad = new RadialGradient(cx, cy, r, colors, positions, Shader.TileMode.CLAMP);
        if (Math.abs(rx - ry) > 1e-4f) {
            gradMatrix.reset();
            gradMatrix.setScale(rx / r, ry / r, cx, cy);
            grad.setLocalMatrix(gradMatrix);
        }
        return grad;
    }

    private void paintInsetShadows(Canvas canvas, Rect b, float w, float h) {
        if (shadows == null || !shadows.hasInset || !ensureInnerPath(b, w, h)) return;
        final Path padPath = activeInnerPath();
        for (int i = shadows.count() - 1; i >= 0; i--) {
            final BoxShadows.Entry e = shadows.get(i);
            if (!e.inset || Rgba.a(e.rgba) == 0) continue;
            final float oxPx = e.offsetX * density;
            final float oyPx = e.offsetY * density;
            final float spreadPx = e.spreadRadius * density;
            final float blurPx = e.blurRadius * density;
            final float sigma = blurPx > 0.5f ? blurPx * BoxShadows.SIGMA_PER_BLUR : 0f;
            final boolean hasHole = buildPath(
                    shadowPath, shapeBytes, b.left + oxPx, b.top + oyPx, w, h, borderPx + spreadPx, density);
            final int saved = canvas.save();
            try {
                canvas.clipPath(padPath);
                shadowPaint.setColor(Rgba.toArgb(e.rgba));
                if (!hasHole) {
                    shadowPaint.setMaskFilter(null);
                    canvas.drawPath(padPath, shadowPaint);
                } else {
                    shadowPath.computeBounds(scratchBounds, true);
                    scratchBounds.union(b.left, b.top, b.right, b.bottom);
                    final float outset = sigma * 4f + 4f;
                    scratchBounds.inset(-outset, -outset);
                    clipPath.rewind();
                    clipPath.setFillType(Path.FillType.EVEN_ODD);
                    clipPath.addRect(scratchBounds, Path.Direction.CW);
                    clipPath.addPath(shadowPath);
                    shadowPaint.setMaskFilter(blurFor(sigma));
                    canvas.drawPath(clipPath, shadowPaint);
                }
            } finally {
                shadowPaint.setMaskFilter(null);
                canvas.restoreToCount(saved);
            }
        }
    }

    @Override
    public void draw(Canvas canvas) {
        final Rect b = getBounds();
        final float w = b.width(), h = b.height();
        if (!(w > 0f) || !(h > 0f) || shapeBytes == null) return;
        ensureOuterPath(b, w, h);
        if (!hasOuterPath) return;
        paintOuterShadows(canvas, b, w, h);
        paintFill(canvas, b, w, h);
        paintInsetShadows(canvas, b, w, h);
        drawInnerBorder(canvas, outerPath, strokePaint, borderArgb, borderPx);
    }

    @Override public void setAlpha(int alpha) {
        fillPaint.setAlpha(alpha);
        strokePaint.setAlpha(alpha);
        shadowPaint.setAlpha(alpha);
    }

    @Override public void setColorFilter(ColorFilter cf) {
        fillPaint.setColorFilter(cf);
        strokePaint.setColorFilter(cf);
        shadowPaint.setColorFilter(cf);
    }

    @SuppressWarnings("deprecation")
    @Override public int getOpacity() { return PixelFormat.TRANSLUCENT; }
}
