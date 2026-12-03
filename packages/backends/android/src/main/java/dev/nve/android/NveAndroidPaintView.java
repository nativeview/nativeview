package dev.nve.android;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.content.Context;
import android.widget.FrameLayout;

/**
 * Shared, container-capable Android View hosting any {@link NveAndroidPaintComponent}.
 *
 * <p>Splits box fill vs border stroke: {@link NveViewStyle#applyBox} keeps the fill and rounded
 * outline on the view's {@code GradientDrawable} background (preserving native {@code clipToOutline}
 * clipping) with zero stroke, while this view draws the border stroke at the end of {@link #onDraw}
 * — cleanly above {@link NvePaintLayer#BEFORE_BORDERS} paint and behind child views (exact CSS
 * stacking order). {@link NvePaintLayer#FOREGROUND} components paint in {@link #onDrawForeground}
 * above children and borders. Child nodes lay out natively inside this {@link FrameLayout}.
 */
public final class NveAndroidPaintView extends FrameLayout {
    private final Paint borderPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF borderRect = new RectF();

    private int nodeId;
    private NveAndroidPaintComponent component;
    private float density = 1f;
    private int borderArgb;
    private float borderWidthPx;
    private float borderRadiusPx;

    public NveAndroidPaintView(Context context) {
        super(context);
        borderPaint.setStyle(Paint.Style.STROKE);
        setWillNotDraw(false);
        setClipChildren(false);
    }

    void bind(int nodeId, NveAndroidPaintComponent component, float density) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        if (this.nodeId == nodeId && this.component == component && Float.floatToRawIntBits(this.density) == Float.floatToRawIntBits(d)) return;
        this.nodeId = nodeId;
        this.component = component;
        this.density = d;
        invalidate();
    }

    public NveAndroidPaintComponent component() { return component; }
    public int nodeId() { return nodeId; }

    /** Updates the border stroke drawn after {@link NvePaintLayer#BEFORE_BORDERS} paint. */
    void setBoxBorder(int borderArgb, float borderWidthPx, float borderRadiusPx) {
        final float w = Float.isFinite(borderWidthPx) && borderWidthPx > 0f ? borderWidthPx : 0f;
        final float r = Float.isFinite(borderRadiusPx) && borderRadiusPx > 0f ? borderRadiusPx : 0f;
        if (this.borderArgb == borderArgb
                && Float.floatToRawIntBits(this.borderWidthPx) == Float.floatToRawIntBits(w)
                && Float.floatToRawIntBits(this.borderRadiusPx) == Float.floatToRawIntBits(r)) return;
        this.borderArgb = borderArgb;
        this.borderWidthPx = w;
        this.borderRadiusPx = r;
        invalidate();
    }

    private void drawLayer(Canvas canvas, NvePaintLayer layer) {
        final NveAndroidPaintComponent c = component;
        if (c == null || c.paintLayer() != layer) return;
        final int saved = canvas.save();
        try {
            c.paint(nodeId, canvas, getWidth(), getHeight(), density);
        } finally {
            canvas.restoreToCount(saved);
        }
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        drawLayer(canvas, NvePaintLayer.BEFORE_BORDERS);
        final int w = getWidth(), h = getHeight();
        if (borderWidthPx <= 0f || (borderArgb >>> 24) == 0 || w <= 0 || h <= 0) return;
        final float inset = borderWidthPx * 0.5f;
        borderRect.set(inset, inset, Math.max(inset, w - inset), Math.max(inset, h - inset));
        borderPaint.setColor(borderArgb);
        borderPaint.setStrokeWidth(borderWidthPx);
        if (borderRadiusPx > 0f) {
            final float r = Math.max(0f, borderRadiusPx - inset);
            canvas.drawRoundRect(borderRect, r, r, borderPaint);
        } else {
            canvas.drawRect(borderRect, borderPaint);
        }
    }

    @Override
    public void onDrawForeground(Canvas canvas) {
        super.onDrawForeground(canvas);
        drawLayer(canvas, NvePaintLayer.FOREGROUND);
    }
}
