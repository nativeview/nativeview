package io.github.nativeview.android.internal;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.LinearGradient;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.PorterDuff;
import android.graphics.PorterDuffXfermode;
import android.graphics.Shader;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.HorizontalScrollView;
import android.widget.ScrollView;

import io.github.nativeview.host.ClipGeometry;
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

    /**
     * Reusable zero-steady-state-allocation two-axis fading-edge mask for {@code ScrollAxes.BOTH},
     * applied inside {@link NvHorizontalScrollView#dispatchDraw} strictly around the content child
     * BEFORE {@code onDrawForeground} draws either the horizontal or vertical scrollbar.
     */
    static final class BothAxisFadeHelper {
        private int fadeLengthPx;
        private final float[] fadeExtents = new float[2];
        private Paint paint;
        private LinearGradient unitGrad;
        private Matrix matrix;

        void setFadeLengthPx(View host, int px) {
            final int clamped = Math.max(0, px);
            if (fadeLengthPx == clamped) return;
            fadeLengthPx = clamped;
            host.invalidate();
        }

        int fadeLengthPx() { return fadeLengthPx; }
        boolean isActive() { return fadeLengthPx > 0; }

        private void ensurePaint() {
            if (paint != null) return;
            unitGrad = new LinearGradient(0f, 0f, 0f, 1f, 0x00000000, 0xFF000000, Shader.TileMode.CLAMP);
            paint = new Paint();
            paint.setXfermode(new PorterDuffXfermode(PorterDuff.Mode.DST_IN));
            paint.setShader(unitGrad);
            matrix = new Matrix();
        }

        void draw(ViewGroup inner, Canvas c, Consumer<Canvas> drawChildren) {
            if (fadeLengthPx <= 0 || inner.getChildCount() == 0) {
                drawChildren.accept(c);
                return;
            }
            final View content = inner.getChildAt(0);
            final ViewParent p = inner.getParent();
            final View outer = p instanceof View ? (View) p : null;
            final int vpW = Math.max(0, inner.getWidth() - inner.getPaddingLeft() - inner.getPaddingRight());
            final int vpH = outer != null
                    ? Math.max(0, outer.getHeight() - outer.getPaddingTop() - outer.getPaddingBottom())
                    : Math.max(0, inner.getHeight() - inner.getPaddingTop() - inner.getPaddingBottom());
            final int sx = inner.getScrollX();
            final int sy = outer != null ? outer.getScrollY() : inner.getScrollY();
            ClipGeometry.FadingEdge.computeExtents(sx, content.getWidth(), vpW, fadeLengthPx, fadeExtents);
            final float left = fadeExtents[0], right = fadeExtents[1];
            ClipGeometry.FadingEdge.computeExtents(sy, content.getHeight(), vpH, fadeLengthPx, fadeExtents);
            final float top = fadeExtents[0], bottom = fadeExtents[1];
            if (left <= 0f && right <= 0f && top <= 0f && bottom <= 0f) {
                drawChildren.accept(c);
                return;
            }
            ensurePaint();
            final float vpLeft = sx + inner.getPaddingLeft();
            final float vpTop = sy + inner.getPaddingTop();
            final float vpRight = vpLeft + vpW;
            final float vpBottom = vpTop + vpH;
            final int layer = c.saveLayer(vpLeft, vpTop, vpRight, vpBottom, null);
            try {
                drawChildren.accept(c);
                if (top > 0f) {
                    matrix.setScale(1f, top);
                    matrix.postTranslate(0f, vpTop);
                    unitGrad.setLocalMatrix(matrix);
                    c.drawRect(vpLeft, vpTop, vpRight, vpTop + top, paint);
                }
                if (bottom > 0f) {
                    matrix.setScale(1f, -bottom);
                    matrix.postTranslate(0f, vpBottom);
                    unitGrad.setLocalMatrix(matrix);
                    c.drawRect(vpLeft, vpBottom - bottom, vpRight, vpBottom, paint);
                }
                if (left > 0f) {
                    matrix.setRotate(-90f);
                    matrix.postScale(left, 1f);
                    matrix.postTranslate(vpLeft, 0f);
                    unitGrad.setLocalMatrix(matrix);
                    c.drawRect(vpLeft, vpTop, vpLeft + left, vpBottom, paint);
                }
                if (right > 0f) {
                    matrix.setRotate(90f);
                    matrix.postScale(right, 1f);
                    matrix.postTranslate(vpRight, 0f);
                    unitGrad.setLocalMatrix(matrix);
                    c.drawRect(vpRight - right, vpTop, vpRight, vpBottom, paint);
                }
            } finally {
                c.restoreToCount(layer);
            }
        }
    }

    static void setBothAxisFadingEdgeLength(View view, int fadePx) {
        if (view instanceof NvHorizontalScrollView) {
            ((NvHorizontalScrollView) view).setBothAxisFadeLengthPx(fadePx);
        }
    }

    private interface SmoothScroll { void by(int dx, int dy); }

    /**
     * Ends the motion of a scroll view. Android has no call for that: a smooth scroll takes the place of a fling, and one that
     * comes right after another smooth scroll ends that at once. Neither of them goes anywhere.
     */
    private static void endMotion(SmoothScroll scroll) {
        scroll.by(0, 0);
        scroll.by(0, 0);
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
        private final NvFlingSpeed speed = new NvFlingSpeed();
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
            if (t >= 0) { smoothScrollTo(getScrollX(), t); settle.armSettle(); } else coast(velocityY);
            if (onFling != null) onFling.accept(velocityY);
        }
        private void coast(int velocity) {
            super.fling(velocity);
            if (getChildCount() > 0) speed.start(getContext(), getScrollY(), velocity, Math.max(0, getChildAt(0).getHeight() - (getHeight() - getPaddingTop() - getPaddingBottom())));
        }
        @Override public void moveTo(int x, int y) {
            if (x == getScrollX() && y == getScrollY()) return;
            final int left = speed.now();
            // What Android has planned leads from the old place to one that nobody wants any more.
            if (left != 0 || settle.isUserActive()) stopFling();
            scrollTo(x, y);
            if (left != 0) coast(left);
        }
        @Override public void stopFling() {
            speed.stop();
            endMotion(this::smoothScrollBy);
        }
        @Override protected void onDetachedFromWindow() {
            NvBoxViews.clearPointerNoneTarget(this);
            settle.cancel();
            super.onDetachedFromWindow();
        }
        @Override public boolean onInterceptTouchEvent(MotionEvent ev) { return interceptScrollTouch(settle, ev, superIntercept, onNativeScrollIntercepted); }
        @Override public boolean onTouchEvent(MotionEvent ev) {
            if (ev.getActionMasked() == MotionEvent.ACTION_DOWN) speed.stop();
            settle.onTouchEvent(ev);
            return super.onTouchEvent(ev);
        }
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
        @Override protected void onScrollChanged(int l, int t, int oldl, int oldt) {
            super.onScrollChanged(l, t, oldl, oldt);
            if (t != oldt && getChildCount() > 0 && getChildAt(0) instanceof NvHorizontalScrollView) {
                ((NvHorizontalScrollView) getChildAt(0)).invalidateForOuterScroll();
            }
        }
        @Override protected void onSizeChanged(int w, int h, int oldw, int oldh) {
            super.onSizeChanged(w, h, oldw, oldh);
            if (h != oldh && getChildCount() > 0 && getChildAt(0) instanceof NvHorizontalScrollView) {
                ((NvHorizontalScrollView) getChildAt(0)).invalidateForOuterScroll();
            }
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
        private final BothAxisFadeHelper bothAxisFade = new BothAxisFadeHelper();
        private final Predicate<MotionEvent> superTouch = super::dispatchTouchEvent;
        private final Predicate<MotionEvent> superIntercept = super::onInterceptTouchEvent;
        private final ScrollMaskState maskState = new ScrollMaskState();
        private final NvScrollSettleHelper settle = new NvScrollSettleHelper(this);
        private final NvFlingSpeed speed = new NvFlingSpeed();
        private boolean pointerEventsNone;
        private final NvBoxContour paddingBox = new NvBoxContour();
        private NvBoxPainter box;
        private final Consumer<Canvas> drawBoxContent = c -> NvBoxViews.drawBoxClipped(this, c, box, paddingBox, superDispatch);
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
            if (t >= 0) { smoothScrollTo(t, getScrollY()); settle.armSettle(); } else coast(velocityX);
            if (onFling != null) onFling.accept(velocityX);
        }
        private void coast(int velocity) {
            super.fling(velocity);
            if (getChildCount() > 0) speed.start(getContext(), getScrollX(), velocity, Math.max(0, getChildAt(0).getWidth() - (getWidth() - getPaddingLeft() - getPaddingRight())));
        }
        @Override public void moveTo(int x, int y) {
            if (x == getScrollX() && y == getScrollY()) return;
            final int left = speed.now();
            // What Android has planned leads from the old place to one that nobody wants any more.
            if (left != 0 || settle.isUserActive()) stopFling();
            scrollTo(x, y);
            if (left != 0) coast(left);
        }
        @Override public void stopFling() {
            speed.stop();
            endMotion(this::smoothScrollBy);
        }
        @Override protected void onDetachedFromWindow() {
            NvBoxViews.clearPointerNoneTarget(this);
            settle.cancel();
            super.onDetachedFromWindow();
        }
        @Override public boolean onInterceptTouchEvent(MotionEvent ev) { return interceptScrollTouch(settle, ev, superIntercept, onNativeScrollIntercepted); }
        @Override public boolean onTouchEvent(MotionEvent ev) {
            if (ev.getActionMasked() == MotionEvent.ACTION_DOWN) speed.stop();
            settle.onTouchEvent(ev);
            return super.onTouchEvent(ev);
        }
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
        void setBothAxisFadeLengthPx(int px) { bothAxisFade.setFadeLengthPx(this, px); }
        void invalidateForOuterScroll() { if (bothAxisFade.isActive()) invalidate(); }
        @Override public void draw(Canvas c) { maskState.draw(this, c, drawClipped); }
        @Override protected void dispatchDraw(Canvas c) { bothAxisFade.draw(this, c, drawBoxContent); }
    }
}
