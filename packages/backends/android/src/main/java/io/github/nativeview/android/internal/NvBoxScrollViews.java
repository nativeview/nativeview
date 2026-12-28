package io.github.nativeview.android.internal;

import android.content.Context;
import android.graphics.Canvas;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.HorizontalScrollView;
import android.widget.ScrollView;

import io.github.nativeview.host.generated.NvMaskImageView;

import java.util.function.Consumer;
import java.util.function.IntConsumer;
import java.util.function.IntUnaryOperator;
import java.util.function.Predicate;

/** ScrollView subclasses for {@link NvBoxViews}, split out to keep each source file under 650 lines. */
final class NvBoxScrollViews {
    private NvBoxScrollViews() {}

    private static final class ScrollMaskState {
        final NvViewBlendMask.MaskHelper helper = new NvViewBlendMask.MaskHelper();
        NvMaskImageView image;
        float density = 1f;

        void set(View v, NvMaskImageView mask, float d) {
            image = mask;
            density = Float.isFinite(d) && d > 0f ? d : 1f;
            helper.set(v, mask, density);
        }

        void draw(View v, Canvas c, Consumer<Canvas> body) {
            helper.draw(v, c, v.getScrollX(), v.getScrollY(), body);
        }
    }

    private static boolean interceptScrollTouch(
            NvScrollSettleHelper settle, MotionEvent ev,
            Predicate<MotionEvent> superIntercept, Runnable onIntercepted) {
        settle.onInterceptDown(ev);
        final boolean intercepted = superIntercept.test(ev);
        if (intercepted && onIntercepted != null) onIntercepted.run();
        return intercepted;
    }

    /** Scroller touch: clip-path, cutout mask, and border_shape gate the down, then pointer-events routing. */
    static boolean dispatchScrollerTouch(ViewGroup v, NvBoxViews.ClipShapeHelper clip, NvBoxPainter box,
            NvMaskImageView mask, float maskDensity,
            boolean pointerEventsNone, MotionEvent ev, Predicate<MotionEvent> superTouch) {
        if (!clip.containsTouch(v, ev)) return false;
        if (ev.getActionMasked() == MotionEvent.ACTION_DOWN) {
            if (!NvMaskPainter.containsPoint(mask, ev.getX(), ev.getY(), v.getWidth(), v.getHeight(), maskDensity)) {
                return false;
            }
            if (box != null && !box.outline().contains(ev.getX(), ev.getY(), v.getWidth(), v.getHeight())) {
                return false;
            }
        }
        return pointerEventsNone ? NvBoxViews.dispatchPointerNoneGroup(v, ev) : superTouch.test(ev);
    }

    static final class NvScrollView extends ScrollView
            implements NvBoxViews.PointerEventsTarget, NvBoxViews.ClipShapeTarget,
            NvBoxViews.BoxClipTarget, NvBoxViews.MaskImageTarget, NvBoxViews.ScrollSettleTarget {
        private final Consumer<Canvas> superDraw = super::draw;
        private final NvBoxViews.ClipShapeHelper clipHelper = new NvBoxViews.ClipShapeHelper();
        private final Consumer<Canvas> drawClipped = c -> clipHelper.draw(this, c, getScrollX(), getScrollY(), superDraw);
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private final Predicate<MotionEvent> superTouch = super::dispatchTouchEvent;
        private final Predicate<MotionEvent> superIntercept = super::onInterceptTouchEvent;
        private final ScrollMaskState maskState = new ScrollMaskState();
        private final NvScrollSettleHelper settle = new NvScrollSettleHelper(this);
        private boolean pointerEventsNone;
        private final NvBoxContour paddingBox = new NvBoxContour();
        private NvBoxPainter box;
        private IntConsumer onFling;
        private IntUnaryOperator flingSnapTarget;
        private Runnable onNativeScrollIntercepted;

        NvScrollView(Context c) { super(c); }
        @Override public void setPointerEventsNone(boolean none) {
            pointerEventsNone = none;
            if (!none) NvBoxViews.clearPointerNoneTarget(this);
        }
        @Override public boolean isPointerEventsNone() { return pointerEventsNone; }
        @Override public void setClipShape(byte[] shapeBytes, float density) { clipHelper.set(this, shapeBytes, density); }
        @Override public void setMaskImage(NvMaskImageView mask) { maskState.set(this, mask, 1f); }
        @Override public void setMaskImage(NvMaskImageView mask, float density) { maskState.set(this, mask, density); }
        @Override public void setBoxClip(NvBoxPainter next, boolean clips) {
            if (box != next) invalidate();
            box = next;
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
        @Override protected void onDetachedFromWindow() {
            NvBoxViews.clearPointerNoneTarget(this);
            settle.cancel();
            super.onDetachedFromWindow();
        }
        @Override public boolean onInterceptTouchEvent(MotionEvent ev) { return interceptScrollTouch(settle, ev, superIntercept, onNativeScrollIntercepted); }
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
            return dispatchScrollerTouch(this, clipHelper, box, maskState.image, maskState.density, pointerEventsNone, ev, superTouch);
        }
        @Override public void draw(Canvas c) { maskState.draw(this, c, drawClipped); }
        @Override protected void dispatchDraw(Canvas c) { NvBoxViews.drawBoxClipped(this, c, box, paddingBox, superDispatch); }
    }

    static final class NvHorizontalScrollView extends HorizontalScrollView
            implements NvBoxViews.PointerEventsTarget, NvBoxViews.ClipShapeTarget,
            NvBoxViews.BoxClipTarget, NvBoxViews.MaskImageTarget, NvBoxViews.ScrollSettleTarget {
        private final Consumer<Canvas> superDraw = super::draw;
        private final NvBoxViews.ClipShapeHelper clipHelper = new NvBoxViews.ClipShapeHelper();
        private final Consumer<Canvas> drawClipped = c -> clipHelper.draw(this, c, getScrollX(), getScrollY(), superDraw);
        private final Consumer<Canvas> superDispatch = super::dispatchDraw;
        private final Predicate<MotionEvent> superTouch = super::dispatchTouchEvent;
        private final Predicate<MotionEvent> superIntercept = super::onInterceptTouchEvent;
        private final ScrollMaskState maskState = new ScrollMaskState();
        private final NvScrollSettleHelper settle = new NvScrollSettleHelper(this);
        private boolean pointerEventsNone;
        private final NvBoxContour paddingBox = new NvBoxContour();
        private NvBoxPainter box;
        private IntConsumer onFling;
        private IntUnaryOperator flingSnapTarget;
        private Runnable onNativeScrollIntercepted;
        private float downX, downY;

        NvHorizontalScrollView(Context c) { super(c); }
        @Override public void setPointerEventsNone(boolean none) {
            pointerEventsNone = none;
            if (!none) NvBoxViews.clearPointerNoneTarget(this);
        }
        @Override public boolean isPointerEventsNone() { return pointerEventsNone; }
        @Override public void setClipShape(byte[] shapeBytes, float density) { clipHelper.set(this, shapeBytes, density); }
        @Override public void setMaskImage(NvMaskImageView mask) { maskState.set(this, mask, 1f); }
        @Override public void setMaskImage(NvMaskImageView mask, float density) { maskState.set(this, mask, density); }
        @Override public void setBoxClip(NvBoxPainter next, boolean clips) {
            if (box != next) invalidate();
            box = next;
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
        @Override protected void onDetachedFromWindow() {
            NvBoxViews.clearPointerNoneTarget(this);
            settle.cancel();
            super.onDetachedFromWindow();
        }
        @Override public boolean onInterceptTouchEvent(MotionEvent ev) { return interceptScrollTouch(settle, ev, superIntercept, onNativeScrollIntercepted); }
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
            return dispatchScrollerTouch(this, clipHelper, box, maskState.image, maskState.density, pointerEventsNone, ev, superTouch);
        }
        @Override public void draw(Canvas c) { maskState.draw(this, c, drawClipped); }
        @Override protected void dispatchDraw(Canvas c) { NvBoxViews.drawBoxClipped(this, c, box, paddingBox, superDispatch); }
    }
}
