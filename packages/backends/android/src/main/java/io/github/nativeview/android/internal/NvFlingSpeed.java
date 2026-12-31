package io.github.nativeview.android.internal;

import android.content.Context;
import android.widget.OverScroller;

/** How fast the fling of a scroll view still is, which the view does not say. A second scroller makes the same motion. */
final class NvFlingSpeed {
    private OverScroller twin;
    private int end;

    /** A fling starts at {@code at} px, in content that goes on to {@code end}. */
    void start(Context context, int at, int velocity, int end) {
        if (twin == null) twin = new OverScroller(context);
        this.end = end;
        twin.fling(at, 0, velocity, 0, 0, end, 0, 0);
    }

    void stop() { if (twin != null) twin.abortAnimation(); }

    /** In px per second. {@code 0} without a fling, and where the content ends. */
    int now() {
        if (twin == null || !twin.computeScrollOffset()) return 0;
        final int way = Integer.signum(twin.getFinalX() - twin.getStartX());
        if (way > 0 ? twin.getCurrX() >= end : twin.getCurrX() <= 0) return 0;
        return way * Math.round(twin.getCurrVelocity());
    }
}
