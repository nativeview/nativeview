package io.github.nativeview.android.internal;

import android.graphics.Insets;
import android.os.Build;
import android.os.CancellationSignal;
import android.view.View;
import android.view.ViewTreeObserver;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimationControlListener;
import android.view.WindowInsetsAnimationController;
import android.view.WindowInsetsController;

/**
 * API 30+ interactive IME drag controller backed by
 * {@link WindowInsetsController#controlWindowInsetsAnimation} with automatic cancellation on
 * focus change. Falls back to {@link NvWindowInsetsBridge#hideSoftInput(View)} on API &lt; 30.
 */
public final class InteractiveImeDrag {
    private final View view;
    private CancellationSignal cancelSignal;
    private WindowInsetsAnimationController controller;
    private ViewTreeObserver.OnGlobalFocusChangeListener focusListener;
    private boolean requested;
    private float currentBottomPx;
    private float pendingDeltaPx;
    private float lastDeltaY;

    public InteractiveImeDrag(View view) { this.view = view; }

    public void begin() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) { NvWindowInsetsBridge.hideSoftInput(view); return; }
        if (requested) return;
        final WindowInsets rootInsets = view.getRootWindowInsets();
        if (rootInsets == null || !rootInsets.isVisible(WindowInsets.Type.ime())) return;
        final WindowInsetsController wic = view.getWindowInsetsController();
        if (wic == null) { NvWindowInsetsBridge.hideSoftInput(view); return; }
        requested = true;
        pendingDeltaPx = 0f;
        lastDeltaY = 0f;
        cancelSignal = new CancellationSignal();
        attachFocusGuard();
        wic.controlWindowInsetsAnimation(
                WindowInsets.Type.ime(), -1L, null, cancelSignal,
                new WindowInsetsAnimationControlListener() {
                    @Override public void onReady(WindowInsetsAnimationController ctrl, int types) {
                        if (!requested) { ctrl.finish(true); return; }
                        controller = ctrl;
                        currentBottomPx = ctrl.getCurrentInsets().bottom;
                        if (pendingDeltaPx > 0f) { applyDelta(pendingDeltaPx); pendingDeltaPx = 0f; }
                    }

                    @Override public void onFinished(WindowInsetsAnimationController ctrl) { cleanup(); }
                    @Override public void onCancelled(WindowInsetsAnimationController ctrl) { cleanup(); }
                });
    }

    /**
     * A drag step ({@code dyPx > 0}: downward). The first downward step starts the drag when
     * {@link #begin} was not called and counts toward it; below API 30 it hides the keyboard.
     */
    public void onDragMove(float dyPx) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) { if (dyPx > 0f) NvWindowInsetsBridge.hideSoftInput(view); return; }
        if (!requested) {
            if (dyPx <= 0f) return;
            begin();
            if (!requested) return;
        }
        lastDeltaY = dyPx;
        if (controller == null) { if (dyPx > 0f) pendingDeltaPx += dyPx; return; }
        applyDelta(dyPx);
    }

    public void end() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return;
        if (controller != null && controller.isReady()) {
            final int hidden = controller.getHiddenStateInsets().bottom;
            final int shown = controller.getShownStateInsets().bottom;
            final float span = Math.max(1f, (float) (shown - hidden));
            final float shownFraction = (currentBottomPx - hidden) / span;
            final boolean keepShown = lastDeltaY < -2f || (lastDeltaY <= 2f && shownFraction > 0.5f);
            controller.finish(keepShown);
        } else if (cancelSignal != null && !cancelSignal.isCanceled()) {
            cancelSignal.cancel();
        }
        cleanup();
    }

    public void cancel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return;
        if (controller != null && controller.isReady()) controller.finish(true);
        else if (cancelSignal != null && !cancelSignal.isCanceled()) cancelSignal.cancel();
        cleanup();
    }

    private void applyDelta(float dyPx) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R || controller == null || !controller.isReady()) return;
        final int hidden = controller.getHiddenStateInsets().bottom;
        final int shown = controller.getShownStateInsets().bottom;
        if (shown <= hidden) return;
        currentBottomPx = Math.max(hidden, Math.min(shown, currentBottomPx - dyPx));
        final float fraction = Math.max(0f, Math.min(1f, (shown - currentBottomPx) / (float) (shown - hidden)));
        controller.setInsetsAndAlpha(Insets.of(0, 0, 0, Math.round(currentBottomPx)), 1f, fraction);
    }

    private void attachFocusGuard() {
        if (focusListener != null) return;
        final ViewTreeObserver vto = view.getViewTreeObserver();
        if (!vto.isAlive()) return;
        focusListener = (oldFocus, newFocus) -> cancel();
        vto.addOnGlobalFocusChangeListener(focusListener);
    }

    private void cleanup() {
        requested = false;
        controller = null;
        cancelSignal = null;
        pendingDeltaPx = 0f;
        if (focusListener != null) {
            final ViewTreeObserver vto = view.getViewTreeObserver();
            if (vto.isAlive()) vto.removeOnGlobalFocusChangeListener(focusListener);
            focusListener = null;
        }
    }
}
