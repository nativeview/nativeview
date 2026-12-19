package io.github.nativeview.android.internal;

import android.os.Handler;
import android.os.Looper;
import android.view.MotionEvent;
import android.view.View;

/** Debounced user-scroll settle detector shared by {@link NvBoxViews} vertical and horizontal scrollers. */
final class NvScrollSettleHelper {
    private static final long SETTLE_DELAY_MS = 60L;
    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private final View host;
    private Runnable onSettled;
    private NvBoxViews.DragCallbacks dragCallbacks;
    private boolean dragging;
    private boolean movedSinceDown;
    private boolean dragNotified;
    private float lastTouchY;
    private boolean pending;
    private int lastX;
    private int lastY;
    private final Runnable check = new Runnable() {
        @Override public void run() {
            if (dragging || !pending) return;
            final int sx = host.getScrollX(), sy = host.getScrollY();
            if (sx != lastX || sy != lastY) {
                lastX = sx; lastY = sy;
                MAIN.postDelayed(this, SETTLE_DELAY_MS);
                return;
            }
            pending = false;
            if (onSettled != null) onSettled.run();
        }
    };

    NvScrollSettleHelper(View host) { this.host = host; }
    void setListener(Runnable listener) { onSettled = listener; }
    void setDragCallbacks(NvBoxViews.DragCallbacks callbacks) { dragCallbacks = callbacks; }

    boolean isUserActive() { return dragging || pending; }

    void onInterceptDown(MotionEvent ev) {
        if (ev.getActionMasked() == MotionEvent.ACTION_DOWN) {
            lastTouchY = ev.getRawY();
            movedSinceDown = false;
            dragNotified = false;
        }
    }

    void armSettle() {
        dragging = false;
        movedSinceDown = false;
        pending = true;
        lastX = host.getScrollX(); lastY = host.getScrollY();
        MAIN.removeCallbacks(check); MAIN.postDelayed(check, SETTLE_DELAY_MS);
    }

    void onTouchEvent(MotionEvent ev) {
        final int action = ev.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            dragging = true; movedSinceDown = false; dragNotified = false;
            lastTouchY = ev.getRawY(); pending = false; MAIN.removeCallbacks(check);
        } else if (action == MotionEvent.ACTION_MOVE) {
            final float curY = ev.getRawY();
            final float dy = curY - lastTouchY;
            lastTouchY = curY;
            dragging = true; pending = false; MAIN.removeCallbacks(check);
            if (dragCallbacks != null) {
                if (!dragNotified && movedSinceDown) {
                    dragNotified = true;
                    dragCallbacks.onDragBegin();
                }
                if (dragNotified && dy != 0f) {
                    dragCallbacks.onDragMove(dy);
                }
            }
        } else if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
            dragging = false;
            if (dragNotified && dragCallbacks != null) {
                dragNotified = false;
                dragCallbacks.onDragEnd();
            }
            if (!movedSinceDown) { pending = false; MAIN.removeCallbacks(check); return; }
            movedSinceDown = false; pending = true;
            lastX = host.getScrollX(); lastY = host.getScrollY();
            MAIN.removeCallbacks(check); MAIN.postDelayed(check, SETTLE_DELAY_MS);
        }
    }

    void onUserScrollChanged() {
        if (dragging) {
            movedSinceDown = true;
            if (!dragNotified && dragCallbacks != null) {
                dragNotified = true;
                dragCallbacks.onDragBegin();
            }
            return;
        }
        pending = true;
        lastX = host.getScrollX(); lastY = host.getScrollY();
        MAIN.removeCallbacks(check); MAIN.postDelayed(check, SETTLE_DELAY_MS);
    }

    void cancel() {
        if (dragNotified && dragCallbacks != null) {
            dragNotified = false;
            dragCallbacks.onDragEnd();
        }
        dragging = false; movedSinceDown = false; pending = false; MAIN.removeCallbacks(check);
    }
}
