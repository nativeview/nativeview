package io.github.nativeview.android.internal;

import android.content.Context;
import android.graphics.Canvas;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.HorizontalScrollView;
import android.widget.ScrollView;

import java.util.function.Consumer;
import java.util.function.IntConsumer;
import java.util.function.IntUnaryOperator;
import java.util.function.Predicate;

import io.github.nativeview.host.BoxShapeNative;

/** ScrollView subclasses for {@link NvBoxViews}, split out to keep each source file under 650 lines. */
final class NvBoxScrollViews {
    private NvBoxScrollViews() {}

    /** Scroller touch: clip-path and border_shape gate the down, then pointer-events routing. */
    static boolean dispatchScrollerTouch(ViewGroup v, NvBoxViews.ClipShapeHelper clip, NvBorderShapeClip shape,
            boolean pointerEventsNone, MotionEvent ev, Predicate<MotionEvent> superTouch) {
        if (!clip.containsTouch(v, ev)) return false;
        if (shape.bytes() != null && ev.getActionMasked() == MotionEvent.ACTION_DOWN
                && !BoxShapeNative.containsPointScaled(shape.bytes(), ev.getX(), ev.getY(), v.getWidth(), v.getHeight(), shape.density())) {
            return false;
        }
        return pointerEventsNone ? NvBoxViews.dispatchPointerNoneGroup(v, ev) : superTouch.test(ev);
    }

    /** Scrolled children clip to the border_shape inner path, else to the viewport rect. */
    static void drawScrollerClipped(View v, Canvas c, NvBorderShapeClip shape, float insetPx, Consumer<Canvas> drawSuper) {
        if (shape.bytes() != null) shape.dispatchDraw(v, c, insetPx, drawSuper);
        else NvBoxViews.drawViewportClipped(v, c, drawSuper);
    }

    static final class NvScrollView extends ScrollView
            implements NvBoxViews.PointerEventsTarget, NvBoxViews.ClipShapeTarget,
            NvBoxViews.BorderShapeTarget, NvBoxViews.MaskImageTarget, NvBoxViews.ScrollSettleTarget {
        private final Consumer<Canvas> superDraw = super::draw;
        private final NvBoxViews.ClipShapeHelper clipHelper = new NvBoxViews.ClipShapeHelper();
        private final Consumer<Canvas> drawClipped = c -> clipHelper.draw(this, c, getScrollX(), getScrollY(), superDraw);
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private final Predicate<MotionEvent> superTouch = super::dispatchTouchEvent;
        private final NvViewBlendMask.MaskHelper maskHelper = new NvViewBlendMask.MaskHelper();
        private final NvScrollSettleHelper settle = new NvScrollSettleHelper(this);
        private boolean pointerEventsNone;
        private final NvBorderShapeClip shapeClip = new NvBorderShapeClip();
        private float shapeInsetPx;
        private IntConsumer onFling;
        private IntUnaryOperator flingSnapTarget;
        private Runnable onNativeScrollIntercepted;

        NvScrollView(Context c) { super(c); }
        @Override public void setPointerEventsNone(boolean none) { pointerEventsNone = none; }
        @Override public boolean isPointerEventsNone() { return pointerEventsNone; }
        @Override public void setClipShape(byte[] shapeBytes, float density) { clipHelper.set(this, shapeBytes, density); }
        @Override public void setMaskImage(io.github.nativeview.host.generated.NvMaskImageView mask) { maskHelper.set(this, mask); }
        @Override public void setBorderShape(byte[] shapeBytes, float density, float insetPx) {
            if (shapeClip.set(shapeBytes, density) | shapeInsetPx != insetPx) invalidate();
            shapeInsetPx = insetPx;
        }
        @Override public void setOnUserScrollSettled(Runnable onSettled) { settle.setListener(onSettled); }
        @Override public void setOnFling(IntConsumer listener) { onFling = listener; }
        @Override public void setFlingSnapTarget(IntUnaryOperator target) { flingSnapTarget = target; }
        @Override public void setOnNativeScrollIntercepted(Runnable listener) { onNativeScrollIntercepted = listener; }
        @Override public void setDragCallbacks(NvBoxViews.DragCallbacks callbacks) { settle.setDragCallbacks(callbacks); }
        @Override public void cancelUserScrollSettle() { settle.cancel(); }
        @Override public void notifyUserScrollChanged() { settle.onUserScrollChanged(); }
        @Override public boolean isUserScrollActive() { return settle.isUserActive(); }
        @Override public void fling(int velocityY) {
            final int t = flingSnapTarget != null ? flingSnapTarget.applyAsInt(velocityY) : -1;
            if (t >= 0) { smoothScrollTo(getScrollX(), t); settle.armSettle(); } else super.fling(velocityY);
            if (onFling != null) onFling.accept(velocityY);
        }
        @Override protected void onDetachedFromWindow() { settle.cancel(); super.onDetachedFromWindow(); }
        @Override public boolean onInterceptTouchEvent(MotionEvent ev) {
            settle.onInterceptDown(ev);
            final boolean intercepted = super.onInterceptTouchEvent(ev);
            if (intercepted && onNativeScrollIntercepted != null) onNativeScrollIntercepted.run();
            return intercepted;
        }
        @Override public boolean onTouchEvent(MotionEvent ev) { settle.onTouchEvent(ev); return super.onTouchEvent(ev); }
        @Override public boolean dispatchTouchEvent(MotionEvent ev) {
            final int act = ev.getActionMasked();
            if (getParent() != null) {
                if (act == MotionEvent.ACTION_DOWN) {
                    if (canScrollVertically(1) || canScrollVertically(-1)) {
                        getParent().requestDisallowInterceptTouchEvent(true);
                    }
                } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
                    getParent().requestDisallowInterceptTouchEvent(false);
                }
            }
            return dispatchScrollerTouch(this, clipHelper, shapeClip, pointerEventsNone, ev, superTouch);
        }
        @Override public void draw(Canvas c) { maskHelper.draw(this, c, getScrollX(), getScrollY(), drawClipped); }
        @Override protected void dispatchDraw(Canvas c) { drawScrollerClipped(this, c, shapeClip, shapeInsetPx, superDispatch); }
    }

    static final class NvHorizontalScrollView extends HorizontalScrollView
            implements NvBoxViews.PointerEventsTarget, NvBoxViews.ClipShapeTarget,
            NvBoxViews.BorderShapeTarget, NvBoxViews.MaskImageTarget, NvBoxViews.ScrollSettleTarget {
        private final Consumer<Canvas> superDraw = super::draw;
        private final NvBoxViews.ClipShapeHelper clipHelper = new NvBoxViews.ClipShapeHelper();
        private final Consumer<Canvas> drawClipped = c -> clipHelper.draw(this, c, getScrollX(), getScrollY(), superDraw);
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private final Predicate<MotionEvent> superTouch = super::dispatchTouchEvent;
        private final NvViewBlendMask.MaskHelper maskHelper = new NvViewBlendMask.MaskHelper();
        private final NvScrollSettleHelper settle = new NvScrollSettleHelper(this);
        private boolean pointerEventsNone;
        private final NvBorderShapeClip shapeClip = new NvBorderShapeClip();
        private float shapeInsetPx;
        private IntConsumer onFling;
        private IntUnaryOperator flingSnapTarget;
        private Runnable onNativeScrollIntercepted;
        private float downX, downY;

        NvHorizontalScrollView(Context c) { super(c); }
        @Override public void setPointerEventsNone(boolean none) { pointerEventsNone = none; }
        @Override public boolean isPointerEventsNone() { return pointerEventsNone; }
        @Override public void setClipShape(byte[] shapeBytes, float density) { clipHelper.set(this, shapeBytes, density); }
        @Override public void setMaskImage(io.github.nativeview.host.generated.NvMaskImageView mask) { maskHelper.set(this, mask); }
        @Override public void setBorderShape(byte[] shapeBytes, float density, float insetPx) {
            if (shapeClip.set(shapeBytes, density) | shapeInsetPx != insetPx) invalidate();
            shapeInsetPx = insetPx;
        }
        @Override public void setOnUserScrollSettled(Runnable onSettled) { settle.setListener(onSettled); }
        @Override public void setOnFling(IntConsumer listener) { onFling = listener; }
        @Override public void setFlingSnapTarget(IntUnaryOperator target) { flingSnapTarget = target; }
        @Override public void setOnNativeScrollIntercepted(Runnable listener) { onNativeScrollIntercepted = listener; }
        @Override public void setDragCallbacks(NvBoxViews.DragCallbacks callbacks) { settle.setDragCallbacks(callbacks); }
        @Override public void cancelUserScrollSettle() { settle.cancel(); }
        @Override public void notifyUserScrollChanged() { settle.onUserScrollChanged(); }
        @Override public boolean isUserScrollActive() { return settle.isUserActive(); }
        @Override public void fling(int velocityX) {
            final int t = flingSnapTarget != null ? flingSnapTarget.applyAsInt(velocityX) : -1;
            if (t >= 0) { smoothScrollTo(t, getScrollY()); settle.armSettle(); } else super.fling(velocityX);
            if (onFling != null) onFling.accept(velocityX);
        }
        @Override protected void onDetachedFromWindow() { settle.cancel(); super.onDetachedFromWindow(); }
        @Override public boolean onInterceptTouchEvent(MotionEvent ev) {
            settle.onInterceptDown(ev);
            final boolean intercepted = super.onInterceptTouchEvent(ev);
            if (intercepted && onNativeScrollIntercepted != null) onNativeScrollIntercepted.run();
            return intercepted;
        }
        @Override public boolean onTouchEvent(MotionEvent ev) { settle.onTouchEvent(ev); return super.onTouchEvent(ev); }
        @Override public boolean dispatchTouchEvent(MotionEvent ev) {
            final int act = ev.getActionMasked();
            if (getParent() != null) {
                if (act == MotionEvent.ACTION_DOWN) {
                    downX = ev.getX();
                    downY = ev.getY();
                } else if (act == MotionEvent.ACTION_MOVE) {
                    final float dx = ev.getX() - downX, dy = ev.getY() - downY;
                    if (Math.abs(dx) > Math.abs(dy)) {
                        final boolean can = dx < 0f ? canScrollHorizontally(1) : canScrollHorizontally(-1);
                        getParent().requestDisallowInterceptTouchEvent(can);
                    }
                } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
                    getParent().requestDisallowInterceptTouchEvent(false);
                }
            }
            return dispatchScrollerTouch(this, clipHelper, shapeClip, pointerEventsNone, ev, superTouch);
        }
        @Override public void draw(Canvas c) { maskHelper.draw(this, c, getScrollX(), getScrollY(), drawClipped); }
        @Override protected void dispatchDraw(Canvas c) { drawScrollerClipped(this, c, shapeClip, shapeInsetPx, superDispatch); }
    }
}
