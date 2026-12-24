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
import io.github.nativeview.host.generated.NvAbi;

import java.util.Arrays;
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
    private final CutoutReader cutoutReader = new CutoutReader();
    private final ViewTreeObserver.OnPreDrawListener followPosition = this::onPreDraw;
    private ViewTreeObserver observedTree;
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
        observedTree = target.getViewTreeObserver();
        observedTree.addOnPreDrawListener(followPosition);
        target.requestApplyInsets();
    }

    /** Layout, moves and scrolling of an ancestor end in a frame, but in no new insets. */
    private boolean onPreDraw() {
        cutoutReader.follow(target, density, publisher);
        return true;
    }

    public void detach() {
        if (!attached) return;
        attached = false;
        if (observedTree != null) {
            // The observer a view was attached with may have been merged into its window's.
            (observedTree.isAlive() ? observedTree : target.getViewTreeObserver()).removeOnPreDrawListener(followPosition);
            observedTree = null;
        }
        cutoutReader.forget();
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
        cutoutReader.publish(v, insets.getDisplayCutout(), density, publisher);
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
        cutoutReader.publish(target, Build.VERSION.SDK_INT >= 28 ? insets.getDisplayCutout() : null, density, publisher);
    }

    /**
     * Copies {@link DisplayCutout} (API 28+: bounding rects and safe insets, API 30+: waterfall
     * insets, API 31+: the bounds of {@code getCutoutPath}) and the place of a surface in its window
     * into a {@link WindowEvents.InsetsPublisher}. What kind of cutout a rectangle is, and how much
     * of it the surface sees, the runtime decides.
     *
     * <p>Insets come once, often before the first layout, while the place changes with every layout,
     * move and scroll: the reader keeps the last cutout and reports it again for each new place.
     * A surface without a size or a window has no place, so nothing is reported for it; "no cutout"
     * is reported only when the window has none.
     */
    public static final class CutoutReader {
        private final int[] location = new int[2];
        private final int[] place = new int[PLACE_FIELDS];
        private final int[] reportedPlace = new int[PLACE_FIELDS];
        private final float[] window = new float[WindowEvents.WINDOW_FIELDS];
        private final float[] rects = new float[NvAbi.DISPLAY_CUTOUT_MAX_RECTS * 4];
        private final RectF pathBounds = new RectF();
        /** The cutout of the last insets; meaningful once {@link #known}. */
        private DisplayCutout cutout;
        private boolean known;

        private static final int PLACE_FIELDS = 6;

        /** New insets arrived for {@code view} (their cutout, or null). */
        public void publish(View view, DisplayCutout next, float density, WindowEvents.InsetsPublisher publisher) {
            placeOf(view);
            publish(next, density, publisher);
        }

        /** Like {@link #publish(View, DisplayCutout, float, WindowEvents.InsetsPublisher)} for a surface that is a part of {@code view}. */
        public void publish(View view, int left, int top, int width, int height, DisplayCutout next,
                float density, WindowEvents.InsetsPublisher publisher) {
            placeIn(view, left, top, width, height);
            publish(next, density, publisher);
        }

        private void publish(DisplayCutout next, float density, WindowEvents.InsetsPublisher publisher) {
            cutout = next;
            known = true;
            report(density, publisher);
        }

        /** Reports the last cutout again when {@code view} is somewhere else than at the last report. */
        public void follow(View view, float density, WindowEvents.InsetsPublisher publisher) {
            if (!known) return;
            placeOf(view);
            if (!Arrays.equals(place, reportedPlace)) report(density, publisher);
        }

        /** The view left its window: its insets and its place there say nothing any more. */
        public void forget() {
            known = false;
            cutout = null;
            Arrays.fill(reportedPlace, 0);
        }

        private void placeOf(View view) {
            if (view.isAttachedToWindow()) view.getLocationInWindow(location);
            else Arrays.fill(location, 0);
            placeIn(view, location[0], location[1], view.getWidth(), view.getHeight());
        }

        private void placeIn(View view, int left, int top, int width, int height) {
            final View root = view.getRootView();
            place[0] = root.getWidth();
            place[1] = root.getHeight();
            place[2] = left;
            place[3] = top;
            place[4] = view.isAttachedToWindow() ? width : 0;
            place[5] = height;
        }

        private void report(float density, WindowEvents.InsetsPublisher publisher) {
            if (place[4] <= 0 || place[5] <= 0) return;
            System.arraycopy(place, 0, reportedPlace, 0, place.length);
            Arrays.fill(window, 0f);
            int flags = 0, count = 0;
            if (Build.VERSION.SDK_INT >= 28 && cutout != null) {
                final float d = density > 0f && Float.isFinite(density) ? density : 1f;
                window[0] = cutout.getSafeInsetTop() / d;
                window[1] = cutout.getSafeInsetRight() / d;
                window[2] = cutout.getSafeInsetBottom() / d;
                window[3] = cutout.getSafeInsetLeft() / d;
                for (int i = 0; i < place.length; i++) window[4 + i] = place[i] / d;
                if (Build.VERSION.SDK_INT >= 30 && !Insets.NONE.equals(cutout.getWaterfallInsets())) {
                    flags = NvAbi.DISPLAY_CUTOUT_FLAG_WATERFALL;
                }
                final List<Rect> bounding = cutout.getBoundingRects();
                for (int i = 0; i < bounding.size() && count < NvAbi.DISPLAY_CUTOUT_MAX_RECTS; i++) {
                    final Rect r = bounding.get(i);
                    if (r == null || r.isEmpty()) continue;
                    pathBounds.set(r);
                    // The path of a single cutout fits tighter than its bounding rect.
                    if (Build.VERSION.SDK_INT >= 31 && bounding.size() == 1) {
                        final Path path = cutout.getCutoutPath();
                        if (path != null && !path.isEmpty()) path.computeBounds(pathBounds, true);
                        if (pathBounds.isEmpty()) pathBounds.set(r);
                    }
                    rects[count * 4] = pathBounds.left / d;
                    rects[count * 4 + 1] = pathBounds.top / d;
                    rects[count * 4 + 2] = pathBounds.width() / d;
                    rects[count * 4 + 3] = pathBounds.height() / d;
                    count++;
                }
            }
            publisher.displayCutout(window, flags, count, rects);
        }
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
