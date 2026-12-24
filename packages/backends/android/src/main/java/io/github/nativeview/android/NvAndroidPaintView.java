package io.github.nativeview.android;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.content.Context;
import android.view.MotionEvent;
import android.widget.FrameLayout;

import io.github.nativeview.android.internal.NvBoxShapeDrawable;
import io.github.nativeview.android.internal.NvBoxViews;
import io.github.nativeview.android.internal.NvViewBlendMask;
import io.github.nativeview.host.BoxShapeNative;
import io.github.nativeview.host.generated.NvMaskImageView;

import java.util.Arrays;

/**
 * Shared, container-capable Android View hosting any {@link NvAndroidPaintComponent}.
 *
 * <p>Splits box fill vs border stroke: {@link NvViewStyle#applyBox} keeps the fill and rounded
 * outline on the view's {@code GradientDrawable} background (preserving native {@code clipToOutline}
 * clipping) with zero stroke, while this view draws the border stroke at the end of {@link #onDraw}
 * — cleanly above {@link NvPaintLayer#BEFORE_BORDERS} paint and behind child views (exact CSS
 * stacking order). {@link NvPaintLayer#FOREGROUND} components paint in {@link #onDrawForeground}
 * above children and borders. Child nodes lay out natively inside this {@link FrameLayout}.
 */
public final class NvAndroidPaintView extends FrameLayout implements NvBoxViews.PointerEventsTarget, NvBoxViews.ClipShapeTarget, NvBoxViews.BorderStrokeTarget, NvBoxViews.MaskImageTarget {
    private final java.util.function.Consumer<Canvas> superDraw = super::draw;
    private final NvBoxViews.ClipShapeHelper clipHelper = new NvBoxViews.ClipShapeHelper();
    private final java.util.function.Consumer<Canvas> drawClipped = c -> clipHelper.draw(this, c, 0f, 0f, superDraw);
    private final NvViewBlendMask.MaskHelper maskHelper = new NvViewBlendMask.MaskHelper();
    private final Paint borderPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF borderRect = new RectF();
    private final Path borderPath = new Path();
    private boolean pointerEventsNone;
    /** The current gesture's down landed outside {@code border_shape}: this view itself ignores it. */
    private boolean downOutsideShape;

    private int nodeId;
    private NvAndroidPaintComponent component;
    private float density = 1f;
    private int borderArgb;
    private float borderWidthPx;
    private float borderRadiusPx;
    private boolean borderContinuous;
    private byte[] borderShapeBytes;
    private float borderShapeDensity = 1f;

    public NvAndroidPaintView(Context context) {
        super(context);
        borderPaint.setStyle(Paint.Style.STROKE);
        setWillNotDraw(false);
        setClipChildren(false);
    }

    void bind(int nodeId, NvAndroidPaintComponent component, float density) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        if (this.nodeId == nodeId && this.component == component && Float.floatToRawIntBits(this.density) == Float.floatToRawIntBits(d)) return;
        this.nodeId = nodeId;
        this.component = component;
        this.density = d;
        invalidate();
    }

    @Override public void setPointerEventsNone(boolean none) { pointerEventsNone = none; }
    @Override public boolean isPointerEventsNone() { return pointerEventsNone; }
    @Override public void setClipShape(byte[] shapeBytes, float density) { clipHelper.set(this, shapeBytes, density); }
    @Override public void setMaskImage(NvMaskImageView mask) { maskHelper.set(this, mask); }
    /**
     * Children never clip to this view (overflow stays visible), so like {@code BoxFrameLayout} with
     * visible overflow a down goes to children first, also to one tucked into a concave
     * {@code border_shape} cutout; only this view's own handling is gated by the shape.
     */
    @Override public boolean dispatchTouchEvent(MotionEvent ev) {
        if (!clipHelper.containsTouch(this, ev)) return false;
        if (ev.getActionMasked() == MotionEvent.ACTION_DOWN) {
            downOutsideShape = borderShapeBytes != null && !BoxShapeNative.containsPointScaled(
                    borderShapeBytes, ev.getX(), ev.getY(), getWidth(), getHeight(), borderShapeDensity);
        }
        return pointerEventsNone ? NvBoxViews.dispatchPointerNoneGroup(this, ev) : super.dispatchTouchEvent(ev);
    }
    @Override public boolean onTouchEvent(MotionEvent ev) {
        if (downOutsideShape) return false;
        NvBoxViews.focusOnTap(this, ev);
        return super.onTouchEvent(ev);
    }
    @Override public void draw(Canvas canvas) { maskHelper.draw(this, canvas, 0f, 0f, drawClipped); }

    public NvAndroidPaintComponent component() { return component; }
    public int nodeId() { return nodeId; }

    /** Updates the border stroke drawn after {@link NvPaintLayer#BEFORE_BORDERS} paint. */
    @Override
    public void setBoxBorder(int borderArgb, float borderWidthPx, float borderRadiusPx, boolean continuous) {
        final float w = Float.isFinite(borderWidthPx) && borderWidthPx > 0f ? borderWidthPx : 0f;
        final float r = Float.isFinite(borderRadiusPx) && borderRadiusPx > 0f ? borderRadiusPx : 0f;
        if (this.borderArgb == borderArgb
                && this.borderContinuous == continuous
                && Float.floatToRawIntBits(this.borderWidthPx) == Float.floatToRawIntBits(w)
                && Float.floatToRawIntBits(this.borderRadiusPx) == Float.floatToRawIntBits(r)) return;
        this.borderArgb = borderArgb;
        this.borderWidthPx = w;
        this.borderRadiusPx = r;
        this.borderContinuous = continuous;
        invalidate();
    }

    @Override
    public void setBoxBorderShape(byte[] shapeBytes, float density) {
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        if (Arrays.equals(this.borderShapeBytes, shapeBytes)
                && Float.floatToRawIntBits(this.borderShapeDensity) == Float.floatToRawIntBits(d)) {
            return;
        }
        this.borderShapeBytes = shapeBytes;
        this.borderShapeDensity = d;
        invalidate();
    }

    private void drawLayer(Canvas canvas, NvPaintLayer layer) {
        final NvAndroidPaintComponent c = component;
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
        drawLayer(canvas, NvPaintLayer.BEFORE_BORDERS);
        final int w = getWidth(), h = getHeight();
        if (borderWidthPx <= 0f || (borderArgb >>> 24) == 0 || w <= 0 || h <= 0) return;
        if (borderShapeBytes != null) {
            if (NvBoxShapeDrawable.buildPath(borderPath, borderShapeBytes, 0f, 0f, w, h, 0f, borderShapeDensity)) {
                NvBoxShapeDrawable.drawInnerBorder(canvas, borderPath, borderPaint, borderArgb, borderWidthPx);
            }
            return;
        }
        final float inset = borderWidthPx * 0.5f;
        borderRect.set(inset, inset, Math.max(inset, w - inset), Math.max(inset, h - inset));
        borderPaint.setColor(borderArgb);
        borderPaint.setStrokeWidth(borderWidthPx);
        if (borderRadiusPx > 0f) {
            final float r = Math.max(0f, borderRadiusPx - inset);
            if (borderContinuous && r > 0f) {
                NvBoxViews.buildRRectPath(borderPath, borderRect, inset, inset,
                        Math.max(0f, w - borderWidthPx), Math.max(0f, h - borderWidthPx), r, true);
                canvas.drawPath(borderPath, borderPaint);
            } else {
                canvas.drawRoundRect(borderRect, r, r, borderPaint);
            }
        } else {
            canvas.drawRect(borderRect, borderPaint);
        }
    }

    @Override
    public void onDrawForeground(Canvas canvas) {
        super.onDrawForeground(canvas);
        drawLayer(canvas, NvPaintLayer.FOREGROUND);
    }
}
