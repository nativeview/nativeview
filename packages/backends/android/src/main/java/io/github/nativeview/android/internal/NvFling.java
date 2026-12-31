package io.github.nativeview.android.internal;

import android.view.MotionEvent;
import android.view.View;
import android.widget.OverScroller;

import java.util.function.IntConsumer;

/**
 * The fling of a scroll view, which goes on from a place that the runtime puts the view at. A scroll view does not say how
 * fast it still is, so a second scroller makes the same motion.
 */
final class NvFling {
    interface SmoothScroll { void by(int dx, int dy); }

    private final View view;
    private final NvScrollSettleHelper settle;
    private final SmoothScroll smoothScroll;
    private final IntConsumer coast;
    private OverScroller twin;
    private int end;

    /** {@code coast} lets {@code view} fling at a speed and says so with {@link #start}. */
    NvFling(View view, NvScrollSettleHelper settle, SmoothScroll smoothScroll, IntConsumer coast) {
        this.view = view;
        this.settle = settle;
        this.smoothScroll = smoothScroll;
        this.coast = coast;
    }

    /** A fling starts at {@code at} px, in content that goes on to {@code end}. */
    void start(int at, int velocity, int end) {
        if (twin == null) twin = new OverScroller(view.getContext());
        this.end = Math.max(0, end);
        twin.fling(at, 0, velocity, 0, 0, this.end, 0, 0);
    }

    /** A finger on the view ends its fling. */
    void onTouch(MotionEvent ev) {
        if (ev.getActionMasked() == MotionEvent.ACTION_DOWN) forget();
        settle.onTouchEvent(ev);
    }

    /**
     * Ends the motion of the view. Android has no call for that: a smooth scroll takes the place of a fling, and one that
     * comes right after another smooth scroll ends that at once. Neither of them goes anywhere.
     */
    void stop() {
        forget();
        smoothScroll.by(0, 0);
        smoothScroll.by(0, 0);
    }

    void moveTo(int x, int y) {
        if (x == view.getScrollX() && y == view.getScrollY()) return;
        final int left = speed();
        // What Android has planned leads from the old place to one that nobody wants any more.
        if (left != 0 || settle.isUserActive()) stop();
        view.scrollTo(x, y);
        if (left != 0) coast.accept(left);
    }

    private void forget() { if (twin != null) twin.abortAnimation(); }

    /** In px per second. {@code 0} without a fling, and where the content ends. */
    private int speed() {
        if (twin == null || !twin.computeScrollOffset()) return 0;
        final int way = Integer.signum(twin.getFinalX() - twin.getStartX());
        if (way > 0 ? twin.getCurrX() >= end : twin.getCurrX() <= 0) return 0;
        return way * Math.round(twin.getCurrVelocity());
    }
}
