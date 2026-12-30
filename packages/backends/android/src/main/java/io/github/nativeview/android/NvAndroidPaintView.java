package io.github.nativeview.android;

import android.graphics.Canvas;
import android.content.Context;
import android.view.MotionEvent;
import android.widget.FrameLayout;

import io.github.nativeview.android.internal.NvBoxPainter;
import io.github.nativeview.android.internal.NvBoxViews;
import io.github.nativeview.android.internal.NvTapFocus;
import io.github.nativeview.android.internal.NvViewBlendMask;
import io.github.nativeview.host.generated.NvMaskImageView;

/**
 * Shared, container-capable Android View hosting any {@link NvAndroidPaintComponent}.
 *
 * <p>Its background paints the box without borders; this view paints the borders after
 * {@link NvPaintLayer#BEFORE_BORDERS} paint and behind child views (CSS stacking order).
 * {@link NvPaintLayer#FOREGROUND} components paint in {@link #onDrawForeground} above children and
 * borders. A component's paint ends at a rounded or shaped outline, like CSS replaced content. Child
 * nodes lay out natively inside this {@link FrameLayout}.
 */
public final class NvAndroidPaintView extends FrameLayout implements NvBoxViews.PointerEventsTarget, NvBoxViews.ClipShapeTarget, NvBoxViews.BoxBorderTarget, NvBoxViews.MaskImageTarget {
    private final java.util.function.Consumer<Canvas> superDraw = super::draw;
    private final NvBoxViews.ClipShapeHelper clipHelper = new NvBoxViews.ClipShapeHelper();
    private final java.util.function.Consumer<Canvas> drawClipped = c -> clipHelper.draw(this, c, 0f, 0f, superDraw);
    private final NvViewBlendMask.MaskHelper maskHelper = new NvViewBlendMask.MaskHelper();
    private boolean pointerEventsNone;
    /** The current gesture's down landed outside {@code border_shape}: this view itself ignores it. */
    private boolean downOutsideShape;

    private int nodeId;
    private NvAndroidPaintComponent component;
    private float density = 1f;
    private NvBoxPainter box;

    public NvAndroidPaintView(Context context) {
        super(context);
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
    @Override public void setMaskImage(NvMaskImageView mask, float density) { maskHelper.set(this, mask, density); }
    /**
     * Children never clip to this view (overflow stays visible), so like {@code BoxFrameLayout} with
     * visible overflow a down goes to children first, also to one tucked into a concave
     * {@code border_shape} cutout; only this view's own handling is gated by the shape.
     */
    @Override public boolean dispatchTouchEvent(MotionEvent ev) {
        if (!clipHelper.containsTouch(this, ev)) return false;
        if (ev.getActionMasked() == MotionEvent.ACTION_DOWN) {
            downOutsideShape = box != null && !box.outline().contains(ev.getX(), ev.getY(), getWidth(), getHeight());
        }
        return pointerEventsNone ? NvBoxViews.dispatchPointerNoneGroup(this, ev) : super.dispatchTouchEvent(ev);
    }
    @Override public boolean onTouchEvent(MotionEvent ev) {
        if (downOutsideShape) return false;
        final boolean hidden = NvTapFocus.touched(this, ev);
        return NvTapFocus.handled(this, hidden, super.onTouchEvent(ev));
    }
    @Override public void draw(Canvas canvas) { maskHelper.draw(this, canvas, 0f, 0f, drawClipped); }

    public NvAndroidPaintComponent component() { return component; }
    public int nodeId() { return nodeId; }

    /** Sets the box whose borders this view paints ({@code null}: none). */
    @Override
    public void setBox(NvBoxPainter next) {
        if (box == next) return;
        box = next;
        invalidate();
    }

    private void drawLayer(Canvas canvas, NvPaintLayer layer) {
        final NvAndroidPaintComponent c = component;
        if (c == null || c.paintLayer() != layer) return;
        final int saved = canvas.save();
        try {
            if (box != null && box.outline().isCurved()) box.clipToOutline(canvas, 0f, 0f, getWidth(), getHeight());
            c.paint(nodeId, canvas, getWidth(), getHeight(), density);
        } finally {
            canvas.restoreToCount(saved);
        }
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        drawLayer(canvas, NvPaintLayer.BEFORE_BORDERS);
        if (box != null) box.paintBorders(canvas, 0f, 0f, getWidth(), getHeight());
    }

    @Override
    public void onDrawForeground(Canvas canvas) {
        super.onDrawForeground(canvas);
        drawLayer(canvas, NvPaintLayer.FOREGROUND);
    }
}
