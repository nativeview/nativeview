package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.drawable.Drawable;
import android.view.View;

import io.github.nativeview.host.SceneSemantics;

import java.util.Arrays;

/** Layout-neutral focus/emphasis outline painted via {@link View#getOverlay()} above children and outside bounds. */
public final class NvOutlineDrawable extends Drawable implements View.OnLayoutChangeListener {
    private final View host;
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private final Path outlinePath = new Path();
    private final SceneSemantics.OutlineShape shape = new SceneSemantics.OutlineShape();
    private float widthPx, offsetPx, radiusPx, density = 1f;
    private int colorArgb;
    private boolean initialized, continuous;
    private byte[] borderShapeBytes;
    private float builtW = -1f, builtH = -1f;
    private boolean hasShapePath;

    NvOutlineDrawable(View host) {
        this.host = host;
        paint.setStyle(Paint.Style.STROKE);
        host.addOnLayoutChangeListener(this);
    }

    void detach() {
        host.removeOnLayoutChangeListener(this);
    }

    void update(int argb, float wPx, float offPx, float rPx, boolean cont, byte[] borderShape, float density) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        if (initialized && colorArgb == argb && continuous == cont
                && Float.floatToRawIntBits(widthPx) == Float.floatToRawIntBits(wPx)
                && Float.floatToRawIntBits(offsetPx) == Float.floatToRawIntBits(offPx)
                && Float.floatToRawIntBits(radiusPx) == Float.floatToRawIntBits(rPx)
                && Float.floatToRawIntBits(this.density) == Float.floatToRawIntBits(d)
                && Arrays.equals(borderShapeBytes, borderShape)) {
            syncBounds(host.getWidth(), host.getHeight());
            return;
        }
        initialized = true;
        colorArgb = argb;
        continuous = cont;
        borderShapeBytes = borderShape;
        this.density = d;
        paint.setColor(argb);
        paint.setStrokeWidth(wPx);
        paint.setStrokeJoin(borderShape != null ? Paint.Join.ROUND : Paint.Join.MITER);
        widthPx = wPx;
        offsetPx = offPx;
        radiusPx = rPx;
        builtW = -1f;
        syncBounds(host.getWidth(), host.getHeight());
        invalidateSelf();
    }

    void syncBounds(int w, int h) {
        final float extent = offsetPx + widthPx;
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

    @Override
    public void draw(Canvas canvas) {
        final float w = host.getWidth(), h = host.getHeight();
        if (!(w > 0f) || !(h > 0f) || !(widthPx > 0f)) return;
        if (borderShapeBytes != null) {
            if (builtW != w || builtH != h) {
                final float midPx = (Float.isFinite(offsetPx) ? offsetPx : 0f) + 0.5f * widthPx;
                hasShapePath = NvBoxShapeDrawable.buildPath(
                        outlinePath, borderShapeBytes, 0f, 0f, w, h, -midPx, density);
                builtW = w;
                builtH = h;
            }
            if (hasShapePath) canvas.drawPath(outlinePath, paint);
            return;
        }
        if (!SceneSemantics.computeOutline(0f, 0f, w, h, radiusPx, widthPx, offsetPx, shape)) return;
        if (continuous && shape.radius > 0f) {
            NvBoxViews.buildRRectPath(outlinePath, rect, shape.x, shape.y, shape.width, shape.height, shape.radius, true);
            canvas.drawPath(outlinePath, paint);
        } else {
            rect.set(shape.x, shape.y, shape.x + shape.width, shape.y + shape.height);
            if (shape.radius > 0f) canvas.drawRoundRect(rect, shape.radius, shape.radius, paint);
            else canvas.drawRect(rect, paint);
        }
    }

    @Override public void setAlpha(int alpha) { paint.setAlpha(alpha); }
    @Override public void setColorFilter(ColorFilter cf) { paint.setColorFilter(cf); }
    @SuppressWarnings("deprecation")
    @Override public int getOpacity() { return PixelFormat.TRANSLUCENT; }
    @Override protected void onBoundsChange(Rect bounds) { super.onBoundsChange(bounds); }
}
