package io.github.nativeview.android.internal;

import android.app.Activity;
import android.content.Context;
import android.graphics.Insets;
import android.graphics.Path;
import android.graphics.Rect;
import android.graphics.RectF;
import android.os.Build;
import android.os.CancellationSignal;
import android.view.DisplayCutout;
import android.view.View;
import android.view.ViewTreeObserver;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.WindowInsetsAnimationControlListener;
import android.view.WindowInsetsAnimationController;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.view.inputmethod.InputMethodManager;

import io.github.nativeview.host.WindowEvents;

import java.util.List;

/**
 * Pure Android SDK (zero AndroidX, {@code minSdk 24}) observer that forwards live
 * {@code KeyboardInsets} (8B LE) and {@code SafeAreaInsets} (16B LE) directly into
 * {@code RuntimeSurface.hostIngress().pushHostEvent(NV_SERVICE_WINDOW, ...)} using pre-allocated byte buffers
 * with deduplication (zero steady-state allocations on 120Hz IME animation frames).
 */
public final class NvWindowInsetsBridge {
    private static final float LEGACY_IME_THRESHOLD_DP = 100f;

    private final View target;
    private final WindowEvents.InsetsPublisher publisher;
    private float density;
    private final boolean osAdjustsResize;
    private final int[] locInWindow = new int[2];
    private final Rect visibleFrame = new Rect();
    private final float[] cutoutRectsF = new float[20];
    private final int[] cutoutKindEdge = new int[8];
    private final int[] tmpKindEdge = new int[2];
    private final float[] tmpRadius = new float[1];
    private final RectF tmpPathBounds = new RectF();
    private boolean imeAnimating;
    private int activeImeDurationMs;
    private ViewTreeObserver.OnGlobalLayoutListener legacyListener;
    private boolean attached;

    public NvWindowInsetsBridge(View target, float density, WindowEvents.Sink sink) {
        this(target, density, detectOsAdjustsResize(windowSoftInputMode(target.getContext())), sink);
    }

    public NvWindowInsetsBridge(View target, float density, boolean osAdjustsResize, WindowEvents.Sink sink) {
        this.target = target;
        this.density = density > 0f && Float.isFinite(density) ? density : 1f;
        this.osAdjustsResize = osAdjustsResize;
        this.publisher = new WindowEvents.InsetsPublisher(sink);
    }

    /** Updates live display density, clearing inset dedup caches and re-requesting insets. */
    public void setDensity(float nextDensity) {
        if (!Float.isFinite(nextDensity) || nextDensity <= 0f || Math.abs(nextDensity - density) <= 1e-4f) return;
        density = nextDensity;
        publisher.reset();
        if (attached) {
            target.requestApplyInsets();
        }
    }

    /** Returns {@code true} when the host window uses legacy {@code SOFT_INPUT_ADJUST_RESIZE}. */
    @SuppressWarnings("deprecation")
    public static boolean detectOsAdjustsResize(int softInputMode) {
        final int adjust = softInputMode & WindowManager.LayoutParams.SOFT_INPUT_MASK_ADJUST;
        return adjust == WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE;
    }

    /** Clamps a window-bottom IME inset (px) to the portion overlapping {@code target} in window coordinates. */
    public static float clampLocalBottomOcclusionPx(int viewBottomInWindow, int rootHeightPx, int imeBottomPx) {
        if (imeBottomPx <= 0 || rootHeightPx <= 0) return 0f;
        final int belowViewPx = Math.max(0, rootHeightPx - viewBottomInWindow);
        return Math.max(0f, imeBottomPx - belowViewPx);
    }

    public void attach() {
        if (attached) return;
        attached = true;
        if (Build.VERSION.SDK_INT >= 30) {
            attachApi30();
        } else {
            attachLegacy();
        }
        target.requestApplyInsets();
    }

    public void detach() {
        if (!attached) return;
        attached = false;
        target.setOnApplyWindowInsetsListener(null);
        if (Build.VERSION.SDK_INT >= 30) {
            target.setWindowInsetsAnimationCallback(null);
        }
        if (legacyListener != null) {
            final ViewTreeObserver vto = target.getViewTreeObserver();
            if (vto.isAlive()) {
                vto.removeOnGlobalLayoutListener(legacyListener);
            }
            legacyListener = null;
        }
    }

    private void attachApi30() {
        target.setOnApplyWindowInsetsListener((v, insets) -> {
            applyInsetsApi30(v, insets, activeImeDurationMs);
            return insets;
        });
        target.setWindowInsetsAnimationCallback(
                new WindowInsetsAnimation.Callback(WindowInsetsAnimation.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                    @Override
                    public void onPrepare(WindowInsetsAnimation animation) {
                        if ((animation.getTypeMask() & WindowInsets.Type.ime()) != 0) {
                            onImeAnimationPrepared();
                        }
                    }

                    @Override
                    public WindowInsetsAnimation.Bounds onStart(
                            WindowInsetsAnimation animation, WindowInsetsAnimation.Bounds bounds) {
                        if ((animation.getTypeMask() & WindowInsets.Type.ime()) != 0) {
                            final long dur = animation.getDurationMillis();
                            activeImeDurationMs = dur > 0L ? (int) Math.min(65535L, dur) : 0;
                        }
                        return bounds;
                    }

                    @Override
                    public WindowInsets onProgress(
                            WindowInsets insets, List<WindowInsetsAnimation> runningAnimations) {
                        boolean hasIme = false;
                        for (int i = 0; i < runningAnimations.size(); i++) {
                            if ((runningAnimations.get(i).getTypeMask() & WindowInsets.Type.ime()) != 0) {
                                hasIme = true;
                                break;
                            }
                        }
                        if (hasIme) {
                            applyImeApi30(target, insets, 0);
                        }
                        return insets;
                    }

                    @Override
                    public void onEnd(WindowInsetsAnimation animation) {
                        if ((animation.getTypeMask() & WindowInsets.Type.ime()) != 0) {
                            onImeAnimationEnded(target.getRootWindowInsets());
                        }
                    }
                });
    }

    /** Marks an IME {@link WindowInsetsAnimation} in flight so {@code onApplyWindowInsets} does not jump to final height on frame 0. */
    public void onImeAnimationPrepared() {
        imeAnimating = true;
    }

    /** Delivers an intermediate IME animation frame (60/120Hz {@code onProgress}). */
    public void onImeAnimationProgress(View v, WindowInsets insets) {
        applyImeApi30(v, insets, 0);
    }

    /** Finishes an IME {@link WindowInsetsAnimation} and latches only the settled IME insets. */
    public void onImeAnimationEnded(WindowInsets latest) {
        imeAnimating = false;
        activeImeDurationMs = 0;
        if (latest != null) {
            applyImeApi30(target, latest, 0);
        }
    }

    /** Package-visible entry point for API 30+ inset delivery (also exercised by Robolectric). */
    public void applyInsetsApi30(View v, WindowInsets insets, int durationMs) {
        if (Build.VERSION.SDK_INT < 30 || insets == null) return;
        final Insets safe = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
        publisher.safeArea(safe.top / density, safe.right / density, safe.bottom / density, safe.left / density);
        publishDisplayCutout(v, insets, density, publisher, locInWindow, cutoutRectsF, cutoutKindEdge, tmpKindEdge, tmpRadius, tmpPathBounds);
        if (!imeAnimating) {
            applyImeApi30(v, insets, durationMs);
        }
    }

    private void applyImeApi30(View v, WindowInsets insets, int durationMs) {
        if (Build.VERSION.SDK_INT < 30 || insets == null) return;
        final Insets ime = insets.getInsets(WindowInsets.Type.ime());
        final boolean visible = insets.isVisible(WindowInsets.Type.ime()) && ime.bottom > 0;
        final float localBottomPx = visible ? localBottomOverlapPx(v, ime.bottom) : 0f;
        final float heightDp = localBottomPx / density;
        publisher.keyboard(heightDp, visible && heightDp > 0.5f, durationMs, osAdjustsResize);
    }

    /** Legacy API 24-29 safe-area extraction, merging {@link DisplayCutout} on API 28+. */
    @SuppressWarnings("deprecation")
    public void applySafeAreaLegacy(WindowInsets insets) {
        if (insets == null) return;
        int top = insets.getSystemWindowInsetTop();
        int right = insets.getSystemWindowInsetRight();
        int bottom = insets.getSystemWindowInsetBottom();
        int left = insets.getSystemWindowInsetLeft();
        if (Build.VERSION.SDK_INT >= 28) {
            final DisplayCutout cutout = insets.getDisplayCutout();
            if (cutout != null) {
                top = Math.max(top, cutout.getSafeInsetTop());
                right = Math.max(right, cutout.getSafeInsetRight());
                bottom = Math.max(bottom, cutout.getSafeInsetBottom());
                left = Math.max(left, cutout.getSafeInsetLeft());
            }
        }
        publisher.safeArea(top / density, right / density, bottom / density, left / density);
        publishDisplayCutout(target, insets, density, publisher, locInWindow, cutoutRectsF, cutoutKindEdge, tmpKindEdge, tmpRadius, tmpPathBounds);
    }

    /**
     * Reads {@link DisplayCutout} (API 28+: bounding rects & safe insets, API 30+: waterfall insets,
     * API 31+: {@code getCutoutPath} bounds refinement) and pushes a deduplicated
     * {@code NV_EVENT_WINDOW_DISPLAY_CUTOUT} payload through {@code publisher}.
     */
    public static void publishDisplayCutout(
            View view, WindowInsets insets, float density, WindowEvents.InsetsPublisher publisher) {
        publishDisplayCutout(view, insets, density, publisher,
                new int[2], new float[20], new int[8], new int[2], new float[1], new RectF());
    }

    private static void publishDisplayCutout(
            View view, WindowInsets insets, float density, WindowEvents.InsetsPublisher publisher,
            int[] loc, float[] rectsF, int[] rectsKindEdge, int[] tmpKE, float[] tmpRad, RectF tmpPathBounds) {
        final float d = density > 0f && Float.isFinite(density) ? density : 1f;
        if (Build.VERSION.SDK_INT < 28 || insets == null) {
            publisher.displayCutout(0f, 0f, 0f, 0f, io.github.nativeview.host.generated.NvAbi.DISPLAY_CUTOUT_KIND_NONE, 0, 0, rectsF, rectsKindEdge);
            return;
        }
        final DisplayCutout cutout = insets.getDisplayCutout();
        if (cutout == null) {
            publisher.displayCutout(0f, 0f, 0f, 0f, io.github.nativeview.host.generated.NvAbi.DISPLAY_CUTOUT_KIND_NONE, 0, 0, rectsF, rectsKindEdge);
            return;
        }
        final float safeTop = cutout.getSafeInsetTop() / d;
        final float safeRight = cutout.getSafeInsetRight() / d;
        final float safeBottom = cutout.getSafeInsetBottom() / d;
        final float safeLeft = cutout.getSafeInsetLeft() / d;
        int flags = 0;
        if (Build.VERSION.SDK_INT >= 30) {
            final Insets wf = cutout.getWaterfallInsets();
            if (wf.left > 0 || wf.top > 0 || wf.right > 0 || wf.bottom > 0) {
                flags |= io.github.nativeview.host.generated.NvAbi.DISPLAY_CUTOUT_FLAG_WATERFALL;
            }
        }
        int viewOffX = 0, viewOffY = 0;
        float vwDp = 0f, vhDp = 0f;
        if (view != null) {
            view.getLocationInWindow(loc);
            viewOffX = loc[0];
            viewOffY = loc[1];
            vwDp = view.getWidth() / d;
            vhDp = view.getHeight() / d;
        }
        final List<Rect> bounding = cutout.getBoundingRects();
        int count = 0;
        int primaryKind = io.github.nativeview.host.generated.NvAbi.DISPLAY_CUTOUT_KIND_NONE;
        for (int i = 0; i < bounding.size() && count < io.github.nativeview.host.generated.NvAbi.DISPLAY_CUTOUT_MAX_RECTS; i++) {
            final Rect r = bounding.get(i);
            if (r == null || r.isEmpty()) continue;
            float rx = (r.left - viewOffX) / d;
            float ry = (r.top - viewOffY) / d;
            float rw = r.width() / d;
            float rh = r.height() / d;
            // Refine single-cutout tight bounds via API 31+ getCutoutPath() when available.
            if (Build.VERSION.SDK_INT >= 31 && bounding.size() == 1) {
                final Path p = cutout.getCutoutPath();
                if (p != null && !p.isEmpty()) {
                    p.computeBounds(tmpPathBounds, true);
                    if (!tmpPathBounds.isEmpty()) {
                        rx = (tmpPathBounds.left - viewOffX) / d;
                        ry = (tmpPathBounds.top - viewOffY) / d;
                        rw = tmpPathBounds.width() / d;
                        rh = tmpPathBounds.height() / d;
                    }
                }
            }
            WindowEvents.classifyCutoutRect(rx, ry, rw, rh, vwDp, vhDp, tmpKE, tmpRad);
            rectsF[count * 5] = rx;
            rectsF[count * 5 + 1] = ry;
            rectsF[count * 5 + 2] = rw;
            rectsF[count * 5 + 3] = rh;
            rectsF[count * 5 + 4] = tmpRad[0];
            rectsKindEdge[count * 2] = tmpKE[0];
            rectsKindEdge[count * 2 + 1] = tmpKE[1];
            if (primaryKind == io.github.nativeview.host.generated.NvAbi.DISPLAY_CUTOUT_KIND_NONE) {
                primaryKind = tmpKE[0];
            }
            count++;
        }
        if (primaryKind == io.github.nativeview.host.generated.NvAbi.DISPLAY_CUTOUT_KIND_NONE
                && (flags & io.github.nativeview.host.generated.NvAbi.DISPLAY_CUTOUT_FLAG_WATERFALL) != 0) {
            primaryKind = io.github.nativeview.host.generated.NvAbi.DISPLAY_CUTOUT_KIND_WATERFALL;
        }
        publisher.displayCutout(safeTop, safeRight, safeBottom, safeLeft, primaryKind, flags, count, rectsF, rectsKindEdge);
    }

    @SuppressWarnings("deprecation")
    private void attachLegacy() {
        target.setOnApplyWindowInsetsListener((v, insets) -> {
            applySafeAreaLegacy(insets);
            return insets;
        });
        legacyListener = () -> {
            final View rootView = target.getRootView();
            if (rootView == null || rootView.getHeight() <= 0) return;
            target.getWindowVisibleDisplayFrame(visibleFrame);
            final int rootHeight = rootView.getHeight();
            final int windowBottomGapPx = Math.max(0, rootHeight - visibleFrame.bottom);
            final float localPx = localBottomOverlapPx(target, windowBottomGapPx);
            final float heightDp = localPx / density;
            publisher.keyboard(heightDp, heightDp >= LEGACY_IME_THRESHOLD_DP, 0, osAdjustsResize);
        };
        target.getViewTreeObserver().addOnGlobalLayoutListener(legacyListener);
    }

    private float localBottomOverlapPx(View v, int imeBottomPx) {
        if (imeBottomPx <= 0) return 0f;
        final View rootView = v.getRootView();
        final int rootHeight = rootView != null ? rootView.getHeight() : 0;
        if (rootHeight <= 0 || v.getHeight() <= 0) {
            return imeBottomPx;
        }
        v.getLocationInWindow(locInWindow);
        final int viewBottom = locInWindow[1] + v.getHeight();
        return clampLocalBottomOcclusionPx(viewBottom, rootHeight, imeBottomPx);
    }

    /** Dismisses the soft keyboard for {@code view}'s window via {@link InputMethodManager}. */
    public static void hideSoftInput(View view) {
        if (view == null || view.getWindowToken() == null) return;
        final InputMethodManager imm =
                (InputMethodManager) view.getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
        if (imm != null) {
            imm.hideSoftInputFromWindow(view.getWindowToken(), 0);
        }
    }

    /**
     * API 30+ interactive IME drag controller backed by
     * {@link WindowInsetsController#controlWindowInsetsAnimation} with automatic cancellation on
     * focus change. Falls back to {@link #hideSoftInput(View)} on API &lt; 30.
     */
    public static final class InteractiveImeDrag {
        private final View view;
        private CancellationSignal cancelSignal;
        private WindowInsetsAnimationController controller;
        private ViewTreeObserver.OnGlobalFocusChangeListener focusListener;
        private boolean requested;
        private float currentBottomPx;
        private float pendingDeltaPx;
        private float lastDeltaY;

        public InteractiveImeDrag(View view) {
            this.view = view;
        }

        public void begin() {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
                hideSoftInput(view);
                return;
            }
            if (requested) return;
            final WindowInsets rootInsets = view.getRootWindowInsets();
            if (rootInsets == null || !rootInsets.isVisible(WindowInsets.Type.ime())) return;
            final WindowInsetsController wic = view.getWindowInsetsController();
            if (wic == null) {
                hideSoftInput(view);
                return;
            }
            requested = true;
            pendingDeltaPx = 0f;
            lastDeltaY = 0f;
            cancelSignal = new CancellationSignal();
            attachFocusGuard();
            wic.controlWindowInsetsAnimation(
                    WindowInsets.Type.ime(),
                    -1L,
                    null,
                    cancelSignal,
                    new WindowInsetsAnimationControlListener() {
                        @Override
                        public void onReady(WindowInsetsAnimationController ctrl, int types) {
                            if (!requested) {
                                ctrl.finish(true);
                                return;
                            }
                            controller = ctrl;
                            currentBottomPx = ctrl.getCurrentInsets().bottom;
                            if (pendingDeltaPx > 0f) {
                                applyDelta(pendingDeltaPx);
                                pendingDeltaPx = 0f;
                            }
                        }

                        @Override
                        public void onFinished(WindowInsetsAnimationController ctrl) {
                            cleanup();
                        }

                        @Override
                        public void onCancelled(WindowInsetsAnimationController ctrl) {
                            cleanup();
                        }
                    });
        }

        /**
         * A drag step ({@code dyPx > 0}: downward). The first downward step starts the drag when
         * {@link #begin} was not called and counts toward it; below API 30 it hides the keyboard.
         */
        public void onDragMove(float dyPx) {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
                if (dyPx > 0f) hideSoftInput(view);
                return;
            }
            if (!requested) {
                if (dyPx <= 0f) return;
                begin();
                if (!requested) return;
            }
            lastDeltaY = dyPx;
            if (controller == null) {
                if (dyPx > 0f) pendingDeltaPx += dyPx;
                return;
            }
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
            if (controller != null && controller.isReady()) {
                controller.finish(true);
            } else if (cancelSignal != null && !cancelSignal.isCanceled()) {
                cancelSignal.cancel();
            }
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
                if (vto.isAlive()) {
                    vto.removeOnGlobalFocusChangeListener(focusListener);
                }
                focusListener = null;
            }
        }
    }

    /** The {@code softInputMode} of the Activity window hosting {@code context}, else {@code 0}. */
    public static int windowSoftInputMode(Context context) {
        final Activity activity = NvViewStyle.findActivity(context);
        if (activity == null) return 0;
        final Window w = activity.getWindow();
        return w != null && w.getAttributes() != null ? w.getAttributes().softInputMode : 0;
    }
}
