package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.DashPathEffect;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.drawable.Drawable;
import android.view.View;

import io.github.nativeview.host.BoxBorders;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.generated.NvTables;

import java.util.Arrays;

/**
 * Layout-neutral decoupled focus ring AND styled CSS outline painted via {@link View#getOverlay()}
 * above children and outside bounds, never colliding with each other.
 */
public final class NvOutlineDrawable extends Drawable implements View.OnLayoutChangeListener {
    private final View host;
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private final Path outlinePath = new Path();
    private final SceneSemantics.OutlineShape shape = new SceneSemantics.OutlineShape();
    private float widthPx, offsetPx, radiusPx, density = 1f;
    private int colorArgb, outlineStyle = NvTables.Values.BorderStyle.SOLID;
    private float ringWidthPx, ringOffsetPx;
    private int ringColorArgb, ringOffsetColorArgb;
    private boolean ringInset;
    private boolean initialized, continuous;
    private byte[] borderShapeBytes;

    NvOutlineDrawable(View host) {
        this.host = host;
        paint.setStyle(Paint.Style.STROKE);
        host.addOnLayoutChangeListener(this);
    }

    void detach() {
        host.removeOnLayoutChangeListener(this);
    }

    void update(
            int argb, float wPx, float offPx, int outStyle,
            int ringArgb, float ringWPx, float ringOffPx, int ringOffArgb, boolean rInset,
            float rPx, boolean cont, byte[] borderShape, float density) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        if (initialized && colorArgb == argb && outlineStyle == outStyle && continuous == cont
                && ringColorArgb == ringArgb && ringOffsetColorArgb == ringOffArgb && ringInset == rInset
                && Float.floatToRawIntBits(widthPx) == Float.floatToRawIntBits(wPx)
                && Float.floatToRawIntBits(offsetPx) == Float.floatToRawIntBits(offPx)
                && Float.floatToRawIntBits(ringWidthPx) == Float.floatToRawIntBits(ringWPx)
                && Float.floatToRawIntBits(ringOffsetPx) == Float.floatToRawIntBits(ringOffPx)
                && Float.floatToRawIntBits(radiusPx) == Float.floatToRawIntBits(rPx)
                && Float.floatToRawIntBits(this.density) == Float.floatToRawIntBits(d)
                && Arrays.equals(borderShapeBytes, borderShape)) {
            syncBounds(host.getWidth(), host.getHeight());
            return;
        }
        initialized = true;
        colorArgb = argb;
        outlineStyle = outStyle;
        widthPx = wPx;
        offsetPx = offPx;
        ringColorArgb = ringArgb;
        ringWidthPx = ringWPx;
        ringOffsetPx = ringOffPx;
        ringOffsetColorArgb = ringOffArgb;
        ringInset = rInset;
        continuous = cont;
        borderShapeBytes = borderShape;
        this.density = d;
        radiusPx = rPx;
        syncBounds(host.getWidth(), host.getHeight());
        invalidateSelf();
    }

    void syncBounds(int w, int h) {
        final float outExt = (outlineStyle != NvTables.Values.BorderStyle.NONE && widthPx > 0f && (colorArgb >>> 24) != 0)
                ? Math.max(0f, offsetPx + widthPx) : 0f;
        final float ringExt = (!ringInset && ringWidthPx > 0f && (ringColorArgb >>> 24) != 0)
                ? Math.max(0f, ringOffsetPx + ringWidthPx) : 0f;
        final float extent = Math.max(outExt, ringExt);
        final int pad = Float.isFinite(extent) && extent > 0f ? Math.min(16384, (int) Math.ceil(extent)) : 0;
        final int right = Math.max(0, w) + pad, bottom = Math.max(0, h) + pad;
        final Rect b = getBounds();
        if (b.left != -pad || b.top != -pad || b.right != right || b.bottom != bottom) setBounds(-pad, -pad, right, bottom);
    }

    @Override
    public void onLayoutChange(
            View v, int left, int top, int right, int bottom,
            int oldLeft, int oldTop, int oldRight, int oldBottom) {
        syncBounds(right - left, bottom - top);
    }

    private void drawBand(Canvas canvas, float w, float h, int argb, float swPx, float offPx, int style) {
        if (!(swPx > 0f) || style == NvTables.Values.BorderStyle.NONE || (argb >>> 24) == 0) return;
        paint.setColor(argb);
        paint.setStrokeWidth(swPx);
        paint.setStrokeJoin(borderShapeBytes != null ? Paint.Join.ROUND : Paint.Join.MITER);
        paint.setStrokeCap(style == NvTables.Values.BorderStyle.DOTTED ? Paint.Cap.ROUND : Paint.Cap.BUTT);
        final float[] pat = BoxBorders.dashPattern(style, swPx);
        paint.setPathEffect(pat != null ? new DashPathEffect(pat, 0f) : null);
        if (borderShapeBytes != null) {
            final float midPx = (Float.isFinite(offPx) ? offPx : 0f) + 0.5f * swPx;
            if (NvBoxShapeDrawable.buildPath(outlinePath, borderShapeBytes, 0f, 0f, w, h, -midPx, density)) {
                canvas.drawPath(outlinePath, paint);
            }
            return;
        }
        if (!SceneSemantics.computeOutline(0f, 0f, w, h, radiusPx, swPx, offPx, shape)) return;
        if (continuous && shape.radius > 0f) {
            NvBoxViews.buildRRectPath(outlinePath, rect, shape.x, shape.y, shape.width, shape.height, shape.radius, true);
            canvas.drawPath(outlinePath, paint);
        } else {
            rect.set(shape.x, shape.y, shape.x + shape.width, shape.y + shape.height);
            if (shape.radius > 0f) canvas.drawRoundRect(rect, shape.radius, shape.radius, paint);
            else canvas.drawRect(rect, paint);
        }
    }

    @Override
    public void draw(Canvas canvas) {
        final float w = host.getWidth(), h = host.getHeight();
        if (!(w > 0f) || !(h > 0f)) return;
        if (ringWidthPx > 0f && (ringColorArgb >>> 24) != 0) {
            if (ringOffsetPx > 0f && (ringOffsetColorArgb >>> 24) != 0) {
                drawBand(canvas, w, h, ringOffsetColorArgb, ringOffsetPx,
                        ringInset ? -ringOffsetPx : 0f, NvTables.Values.BorderStyle.SOLID);
            }
            drawBand(canvas, w, h, ringColorArgb, ringWidthPx,
                    ringInset ? -(ringOffsetPx + ringWidthPx) : ringOffsetPx, NvTables.Values.BorderStyle.SOLID);
        }
        if (widthPx > 0f && outlineStyle != NvTables.Values.BorderStyle.NONE && (colorArgb >>> 24) != 0) {
            if (outlineStyle == NvTables.Values.BorderStyle.DOUBLE && widthPx >= 3f) {
                final float band = Math.max(1f, (float) Math.floor(widthPx / 3f));
                drawBand(canvas, w, h, colorArgb, band, offsetPx, NvTables.Values.BorderStyle.SOLID);
                drawBand(canvas, w, h, colorArgb, band, offsetPx + widthPx - band, NvTables.Values.BorderStyle.SOLID);
            } else {
                drawBand(canvas, w, h, colorArgb, widthPx, offsetPx, outlineStyle);
            }
        }
    }

    @Override public void setAlpha(int alpha) { paint.setAlpha(alpha); }
    @Override public void setColorFilter(ColorFilter cf) { paint.setColorFilter(cf); }
    @SuppressWarnings("deprecation")
    @Override public int getOpacity() { return PixelFormat.TRANSLUCENT; }
    @Override protected void onBoundsChange(Rect bounds) { super.onBoundsChange(bounds); }
}
