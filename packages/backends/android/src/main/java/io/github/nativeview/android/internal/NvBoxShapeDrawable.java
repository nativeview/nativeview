package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Outline;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;

import io.github.nativeview.host.BackgroundFill;
import io.github.nativeview.host.BoxBorders;
import io.github.nativeview.host.BoxShapeNative;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvBoxShadowsView;
import io.github.nativeview.host.generated.NvTables;

import java.util.Arrays;
import java.util.Objects;

/**
 * Drawable rendering unified {@code Visual::border_shape} boxes: Canvas-blurred outer drop shadows
 * (concave-safe, never hardware {@code Outline.setPath}), solid / wide-gamut / gradient fills,
 * inset shadows, and concave-safe {@code clipPath + 2w} inner borders.
 *
 * <p>{@code borderPx} is the border width that insets the padding box (inset shadows); the stroke
 * paints only when {@code borderArgb} is visible, so a host that strokes the border elsewhere
 * ({@code NvAndroidPaintView}) passes a transparent color with the real width.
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

    private final NvBackgroundFillPainter fillPainter = new NvBackgroundFillPainter();
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint sideFillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final NvBoxBordersDrawable.DashCache dashCache = new NvBoxBordersDrawable.DashCache();
    private final NvShapeShadowPainter shadowPainter = new NvShapeShadowPainter();
    private final Path outerPath = new Path();
    private final Path innerPath = new Path();
    private final Path scratchPath = new Path();

    private byte[] shapeBytes;
    private int borderArgb;
    private float borderPx;
    private int borderStyle = NvTables.Values.BorderStyle.SOLID;
    private boolean hasPerSideBorders;
    private final float[] sideWidthsPx = new float[4];
    private final int[] sideColorsArgb = new int[4];
    private final int[] sideStyles = new int[4];
    private NvBoxShadowsView shadows;
    private float density = 1f;

    private float builtW = -1f, builtH = -1f;
    private int builtLeft = Integer.MIN_VALUE, builtTop = Integer.MIN_VALUE;
    private boolean hasOuterPath, hasInnerPath, innerPathBuilt;

    public NvBoxShapeDrawable() {
        strokePaint.setStyle(Paint.Style.STROKE);
        strokePaint.setStrokeJoin(Paint.Join.ROUND);
        strokePaint.setStrokeCap(Paint.Cap.ROUND);
        sideFillPaint.setStyle(Paint.Style.FILL);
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
            NvBoxShadowsView shadows,
            float density) {
        update(shapeBytes, fill, bgArgb, bgWideColor, hasWideFill, borderArgb, borderPx,
                NvTables.Values.BorderStyle.SOLID, null, false, shadows, density);
    }

    public void update(
            byte[] shapeBytes,
            BackgroundFill fill,
            int bgArgb,
            long bgWideColor,
            boolean hasWideFill,
            int borderArgb,
            float borderPx,
            int borderStyle,
            BoxBorders.Resolved rb,
            boolean drawBorders,
            NvBoxShadowsView shadows,
            float density) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        final float bw = Float.isFinite(borderPx) && borderPx > 0f ? borderPx : 0f;
        final boolean perSide = drawBorders && rb != null && rb.hasVisibleBorder() && !rb.isUniformBorder();
        boolean sidesChanged = this.hasPerSideBorders != perSide;
        if (perSide) {
            for (int i = 0; i < 4; i++) {
                final float wp = rb.widths[i] * d;
                final int ca = Rgba.toArgb(rb.colors[i]);
                final int st = rb.styles[i];
                if (Float.floatToRawIntBits(sideWidthsPx[i]) != Float.floatToRawIntBits(wp)
                        || sideColorsArgb[i] != ca || sideStyles[i] != st) {
                    sidesChanged = true;
                }
                sideWidthsPx[i] = wp;
                sideColorsArgb[i] = ca;
                sideStyles[i] = st;
            }
        }
        if (!sidesChanged
                && Arrays.equals(this.shapeBytes, shapeBytes)
                && fillPainter.equalsState(fill, bgArgb, bgWideColor, hasWideFill)
                && this.borderArgb == borderArgb
                && this.borderStyle == borderStyle
                && Float.floatToRawIntBits(this.borderPx) == Float.floatToRawIntBits(bw)
                && Objects.equals(this.shadows, shadows)
                && Float.floatToRawIntBits(this.density) == Float.floatToRawIntBits(d)) {
            return;
        }
        this.shapeBytes = shapeBytes;
        fillPainter.update(fill, bgArgb, bgWideColor, hasWideFill);
        this.borderArgb = borderArgb;
        this.borderPx = bw;
        this.borderStyle = borderStyle;
        this.hasPerSideBorders = perSide;
        this.shadows = shadows;
        this.density = d;
        builtW = -1f;
        invalidateSelf();
    }

    @Override
    public void getOutline(Outline outline) {
        // Concave paths throw or fail in HWUI elevation on API < 30; outer shadows paint on Canvas
        // via BlurMaskFilter instead of hardware elevation.
        outline.setEmpty();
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

    @Override
    public void draw(Canvas canvas) {
        final Rect b = getBounds();
        final float w = b.width(), h = b.height();
        if (!(w > 0f) || !(h > 0f) || shapeBytes == null) return;
        ensureOuterPath(b, w, h);
        if (!hasOuterPath) return;
        shadowPainter.paintOuter(canvas, shadows, shapeBytes, outerPath, b.left, b.top, w, h, borderPx, density);
        fillPainter.paint(canvas, outerPath, b, w, h);
        if (NvShapeShadowPainter.hasInset(shadows) && ensureInnerPath(b, w, h)) {
            shadowPainter.paintInset(canvas, shadows, shapeBytes, activeInnerPath(), b.left, b.top, w, h, borderPx, density);
        }
        if (hasPerSideBorders) {
            final int saved = canvas.save();
            try {
                canvas.clipPath(outerPath);
                NvBoxBordersDrawable.drawPerSide(
                        canvas, b, sideFillPaint, strokePaint, scratchPath, dashCache,
                        sideWidthsPx, sideColorsArgb, sideStyles, density);
            } finally {
                canvas.restoreToCount(saved);
            }
        } else if (borderPx > 0f && borderStyle != NvTables.Values.BorderStyle.NONE && (borderArgb >>> 24) != 0) {
            if (borderStyle == NvTables.Values.BorderStyle.DOUBLE
                    && borderPx >= BoxBorders.DOUBLE_BORDER_MIN_WIDTH * density) {
                final float band = borderPx / 3f;
                strokePaint.setPathEffect(null);
                drawInnerBorder(canvas, outerPath, strokePaint, borderArgb, band);
                if (buildPath(scratchPath, shapeBytes, b.left, b.top, w, h, borderPx - band, density)) {
                    drawInnerBorder(canvas, scratchPath, strokePaint, borderArgb, band);
                }
            } else if (borderStyle == NvTables.Values.BorderStyle.DASHED
                    || borderStyle == NvTables.Values.BorderStyle.DOTTED) {
                if (buildPath(scratchPath, shapeBytes, b.left, b.top, w, h, borderPx * 0.5f, density)) {
                    dashCache.apply(strokePaint, borderStyle, borderPx, borderPx, borderArgb, Paint.Join.ROUND);
                    canvas.drawPath(scratchPath, strokePaint);
                } else {
                    dashCache.apply(strokePaint, borderStyle, borderPx * 2f, borderPx, borderArgb, Paint.Join.ROUND);
                    final int saved = canvas.save();
                    try {
                        canvas.clipPath(outerPath);
                        canvas.drawPath(outerPath, strokePaint);
                    } finally {
                        canvas.restoreToCount(saved);
                    }
                }
            } else {
                strokePaint.setPathEffect(null);
                drawInnerBorder(canvas, outerPath, strokePaint, borderArgb, borderPx);
            }
        }
    }

    @Override public void setAlpha(int alpha) {
        fillPainter.setAlpha(alpha);
        strokePaint.setAlpha(alpha);
        sideFillPaint.setAlpha(alpha);
        shadowPainter.setAlpha(alpha);
    }

    @Override public void setColorFilter(ColorFilter cf) {
        fillPainter.setColorFilter(cf);
        strokePaint.setColorFilter(cf);
        sideFillPaint.setColorFilter(cf);
        shadowPainter.setColorFilter(cf);
    }

    @SuppressWarnings("deprecation")
    @Override public int getOpacity() { return PixelFormat.TRANSLUCENT; }
}
