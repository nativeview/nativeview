package io.github.nativeview.android.internal;

import android.app.Activity;
import android.content.Context;
import android.graphics.Insets;
import android.graphics.Rect;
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
    /** Destination for canonical {@code NV_SERVICE_WINDOW} inset payloads. */
    public interface PushSink {
        void push(int serviceId, int eventId, byte[] payload);
    }

    private static final float LEGACY_IME_THRESHOLD_DP = 100f;

    private final View target;
    private final PushSink sink;
    private float density;
    private final boolean osAdjustsResize;
    private final byte[] kbBuf = new byte[NvAbi.WINDOW_KEYBOARD_INSETS_BYTES];
    private final byte[] lastKb = new byte[NvAbi.WINDOW_KEYBOARD_INSETS_BYTES];
    private boolean hasLastKb;
    private final byte[] safeBuf = new byte[NvAbi.WINDOW_SAFE_AREA_INSETS_BYTES];
    private final byte[] lastSafe = new byte[NvAbi.WINDOW_SAFE_AREA_INSETS_BYTES];
    private boolean hasLastSafe;
    private final int[] locInWindow = new int[2];
    private final Rect visibleFrame = new Rect();
    private boolean imeAnimating;
    private int activeImeDurationMs;
    private ViewTreeObserver.OnGlobalLayoutListener legacyListener;
    private boolean attached;

    public NvWindowInsetsBridge(View target, float density, PushSink sink) {
        this(target, density, detectOsAdjustsResize(windowSoftInputMode(target.getContext())), sink);
    }

    public NvWindowInsetsBridge(View target, float density, boolean osAdjustsResize, PushSink sink) {
        this.target = target;
        this.density = density > 0f && Float.isFinite(density) ? density : 1f;
        this.osAdjustsResize = osAdjustsResize;
        this.sink = sink;
    }

    /** Updates live display density, clearing inset dedup caches and re-requesting insets. */
    public void setDensity(float nextDensity) {
        if (!Float.isFinite(nextDensity) || nextDensity <= 0f || Math.abs(nextDensity - density) <= 1e-4f) return;
        density = nextDensity;
        hasLastKb = false;
        hasLastSafe = false;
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

    /** Encodes canonical 8-byte LE {@code NV_EVENT_WINDOW_KEYBOARD_INSETS} payload in place. */
    public static void encodeKeyboardInsetsLe(float heightDp, int durationMs, int flags, byte[] out) {
        final float h = (Float.isFinite(heightDp) && heightDp > 0f) ? heightDp : 0f;
        final int clampedDur = Math.max(0, Math.min(65535, durationMs));
        final int effFlags = h > 0f ? flags : (flags & ~NvAbi.KEYBOARD_INSET_FLAG_VISIBLE);
        writeF32Le(out, 0, h);
        writeU16Le(out, 4, clampedDur);
        writeU16Le(out, 6, effFlags);
    }

    /** Encodes canonical 16-byte LE {@code NV_EVENT_WINDOW_SAFE_AREA_INSETS} payload in place. */
    public static void encodeSafeAreaInsetsLe(float topDp, float rightDp, float bottomDp, float leftDp, byte[] out) {
        writeF32Le(out, 0, sanitizeNonNeg(topDp));
        writeF32Le(out, 4, sanitizeNonNeg(rightDp));
        writeF32Le(out, 8, sanitizeNonNeg(bottomDp));
        writeF32Le(out, 12, sanitizeNonNeg(leftDp));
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

    /** Finishes an IME {@link WindowInsetsAnimation} and latches the settled insets. */
    public void onImeAnimationEnded(WindowInsets latest) {
        imeAnimating = false;
        activeImeDurationMs = 0;
        if (latest != null) {
            applyInsetsApi30(target, latest, 0);
        }
    }

    /** Package-visible entry point for API 30+ inset delivery (also exercised by Robolectric). */
    public void applyInsetsApi30(View v, WindowInsets insets, int durationMs) {
        if (Build.VERSION.SDK_INT < 30 || insets == null) return;
        final Insets safe = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
        pushSafeArea(safe.top / density, safe.right / density, safe.bottom / density, safe.left / density);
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
        final boolean effectiveVisible = visible && heightDp > 0.5f;
        final int flags = (effectiveVisible ? NvAbi.KEYBOARD_INSET_FLAG_VISIBLE : 0)
                | (osAdjustsResize ? NvAbi.KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE : 0);
        pushKeyboard(effectiveVisible ? heightDp : 0f, durationMs, flags);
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
        pushSafeArea(top / density, right / density, bottom / density, left / density);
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
            final boolean visible = heightDp >= LEGACY_IME_THRESHOLD_DP;
            final int flags = (visible ? NvAbi.KEYBOARD_INSET_FLAG_VISIBLE : 0)
                    | (osAdjustsResize ? NvAbi.KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE : 0);
            pushKeyboard(visible ? heightDp : 0f, 0, flags);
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

    private void pushKeyboard(float heightDp, int durationMs, int flags) {
        encodeKeyboardInsetsLe(heightDp, durationMs, flags, kbBuf);
        if (hasLastKb && Arrays.equals(lastKb, kbBuf)) return;
        System.arraycopy(kbBuf, 0, lastKb, 0, kbBuf.length);
        hasLastKb = true;
        sink.push(NvAbi.SERVICE_WINDOW, NvAbi.EVENT_WINDOW_KEYBOARD_INSETS, kbBuf);
    }

    private void pushSafeArea(float topDp, float rightDp, float bottomDp, float leftDp) {
        encodeSafeAreaInsetsLe(topDp, rightDp, bottomDp, leftDp, safeBuf);
        if (hasLastSafe && Arrays.equals(lastSafe, safeBuf)) return;
        System.arraycopy(safeBuf, 0, lastSafe, 0, safeBuf.length);
        hasLastSafe = true;
        sink.push(NvAbi.SERVICE_WINDOW, NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS, safeBuf);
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
                                ctrl.finish(ctrl.isShownInitially());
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

        public void onDragMove(float dyPx) {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return;
            if (!requested) {
                if (dyPx > 0f) begin();
                return;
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
                controller.finish(controller.isShownInitially());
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

    private static int windowSoftInputMode(Context context) {
        final Activity activity = NvViewStyle.findActivity(context);
        if (activity == null) return 0;
        final Window w = activity.getWindow();
        return w != null && w.getAttributes() != null ? w.getAttributes().softInputMode : 0;
    }

    private static float sanitizeNonNeg(float v) {
        return Float.isFinite(v) && v > 0f ? v : 0f;
    }

    private static void writeU16Le(byte[] dst, int off, int v) {
        dst[off] = (byte) (v & 0xFF);
        dst[off + 1] = (byte) ((v >>> 8) & 0xFF);
    }

    private static void writeF32Le(byte[] dst, int off, float v) {
        final int bits = Float.floatToRawIntBits(v);
        dst[off] = (byte) (bits & 0xFF);
        dst[off + 1] = (byte) ((bits >>> 8) & 0xFF);
        dst[off + 2] = (byte) ((bits >>> 16) & 0xFF);
        dst[off + 3] = (byte) ((bits >>> 24) & 0xFF);
    }
}
