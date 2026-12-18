package io.github.nativeview.splash;

import android.animation.Animator;
import android.animation.ValueAnimator;
import android.app.Activity;
import android.graphics.drawable.ColorDrawable;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.util.DisplayMetrics;
import android.view.View;
import android.view.ViewTreeObserver;
import android.view.Window;
import android.window.SplashScreenView;

import io.github.nativeview.splash.generated.NvSplashExitKindPolicy;

import java.lang.ref.WeakReference;

/**
 * Pure Android SDK splash controller (zero AndroidX):
 * <ul>
 *   <li>API 31+ (Android 12+): holds the native OS {@link android.window.SplashScreen} via
 *       {@link ViewTreeObserver.OnPreDrawListener} and animates exit via
 *       {@link android.window.SplashScreen#setOnExitAnimationListener}.</li>
 *   <li>API 24–30 fallback: delegates to {@link SplashLegacyOverlay}.</li>
 * </ul>
 */
public final class NativeSplashHost {
    public static final int STATE_VISIBLE = 1;
    public static final int STATE_HIDING = 2;
    public static final int STATE_HIDDEN = 3;

    public static final int EXIT_INSTANT = NvSplashExitKindPolicy.EXIT_KIND_INSTANT;
    public static final int EXIT_FADE = NvSplashExitKindPolicy.EXIT_KIND_FADE;
    public static final int EXIT_SCALE_FADE = NvSplashExitKindPolicy.EXIT_KIND_SCALE_FADE;

    private static final long SAFETY_FINISH_MARGIN_MS = 500L;

    /** Immutable splash geometry and visibility snapshot in logical {@code dp}. */
    public static final class Metrics {
        public final boolean visible;
        public final boolean hasIconRect;
        public final float iconX;
        public final float iconY;
        public final float iconWidth;
        public final float iconHeight;
        public final float viewportWidth;
        public final float viewportHeight;

        public Metrics(
                boolean visible,
                boolean hasIconRect,
                float iconX,
                float iconY,
                float iconWidth,
                float iconHeight,
                float viewportWidth,
                float viewportHeight) {
            this.visible = visible;
            this.hasIconRect = hasIconRect;
            this.iconX = iconX;
            this.iconY = iconY;
            this.iconWidth = iconWidth;
            this.iconHeight = iconHeight;
            this.viewportWidth = viewportWidth;
            this.viewportHeight = viewportHeight;
        }
    }

    private static final class PendingExit {
        final int kind;
        final int durationMs;
        final int scaleX1000;

        PendingExit(int kind, int durationMs, int scaleX1000) {
            this.kind = kind;
            this.durationMs = durationMs;
            this.scaleX1000 = scaleX1000;
        }
    }

    private final Object lock = new Object();
    private final SplashConfig config;
    private final int sdkInt;
    private final boolean isRecreation;
    private final Looper mainLooper;
    private final Handler mainHandler;
    private final WeakReference<Activity> activityRef;

    private volatile int state;
    private volatile boolean autoHidePrevented;
    private volatile boolean firstFrameCommitted;
    private volatile Boolean animatorsEnabledOverride;
    private volatile Metrics cachedMetrics;

    private PendingExit pendingExit;
    private ViewTreeObserver.OnPreDrawListener preDrawListener;
    private WeakReference<View> preDrawHostViewRef;
    private View.OnLayoutChangeListener layoutChangeListener;
    private WeakReference<View> layoutHostViewRef;
    private Object activeSplashScreenView; // android.window.SplashScreenView on API 31+
    private SplashLegacyOverlay legacyOverlay;
    private Animator activeAnimator;
    private Runnable safetyFinishRunnable;
    private boolean destroyed;

    public NativeSplashHost(Activity activity) {
        this(activity, SplashConfig.fromActivity(activity), Build.VERSION.SDK_INT, false);
    }

    public NativeSplashHost(Activity activity, boolean isRecreation) {
        this(activity, SplashConfig.fromActivity(activity), Build.VERSION.SDK_INT, isRecreation);
    }

    public NativeSplashHost(Activity activity, SplashConfig config) {
        this(activity, config, Build.VERSION.SDK_INT, false);
    }

    NativeSplashHost(Activity activity, SplashConfig config, int sdkInt) {
        this(activity, config, sdkInt, false);
    }

    NativeSplashHost(Activity activity, SplashConfig config, int sdkInt, boolean isRecreation) {
        this.activityRef = activity != null ? new WeakReference<>(activity) : null;
        this.config = config != null
                ? config
                : new SplashConfig(false, false, null, null, SplashValidator.defaultImageWidthDp());
        this.sdkInt = sdkInt;
        this.isRecreation = isRecreation;
        this.mainLooper = Looper.getMainLooper();
        this.mainHandler = this.mainLooper != null ? new Handler(this.mainLooper) : null;
        final boolean active = this.config.hasSplash && !isRecreation;
        this.state = active ? STATE_VISIBLE : STATE_HIDDEN;
        this.cachedMetrics = computeInitialMetrics(activity, this.config, active);
    }

    public SplashConfig config() {
        return config;
    }

    /** Test hook overriding {@link ValueAnimator#areAnimatorsEnabled()}. */
    public void setAnimatorsEnabledOverride(Boolean enabled) {
        this.animatorsEnabledOverride = enabled;
    }

    /** Attaches the API 31+ SplashScreen hooks or API 24–30 fallback overlay to the Activity. */
    public void attach() {
        if (!config.hasSplash || isRecreation) return;
        final Activity activity = activity();
        if (activity == null) return;
        runOnMain(() -> {
            synchronized (lock) {
                if (destroyed || state != STATE_VISIBLE) return;
            }
            installLayoutObserverOnMain(activity);
            if (sdkInt >= 31) {
                attachApi31(activity);
            } else {
                final SplashLegacyOverlay mounted = SplashLegacyOverlay.mount(activity, config);
                if (mounted == null) return;
                synchronized (lock) {
                    if (destroyed || state != STATE_VISIBLE) {
                        SplashLegacyOverlay.removeFromParent(mounted.root);
                        return;
                    }
                    legacyOverlay = mounted;
                }
            }
            refreshMetricsOnMain();
        });
    }

    public void preventAutoHide() {
        autoHidePrevented = true;
    }

    /** Dismisses immediately on first frame unless held by config or {@link #preventAutoHide()}. */
    public void notifyFirstFrame() {
        firstFrameCommitted = true;
        final boolean shouldDismiss;
        synchronized (lock) {
            shouldDismiss = state == STATE_VISIBLE && !config.holdManual && !autoHidePrevented;
        }
        if (shouldDismiss) {
            hide(EXIT_INSTANT, 0, 0);
        }
    }

    /** Unconditionally dismisses the splash overlay (e.g. fatal host load error). */
    public void forceHide() {
        final PendingExit exit = new PendingExit(EXIT_INSTANT, 0, 0);
        synchronized (lock) {
            if (destroyed || state == STATE_HIDDEN) return;
            pendingExit = exit;
            state = STATE_HIDDEN;
        }
        runOnMain(() -> performHideOnMain(exit, true));
    }

    /** Validates and begins dismissing the splash screen; returns {@code false} on invalid args. */
    public boolean hide(int kindRaw, int durationMs, int scaleX1000) {
        if (!SplashValidator.isValidExit(kindRaw, durationMs, scaleX1000)) {
            return false;
        }
        final boolean immediate;
        final PendingExit exit = new PendingExit(kindRaw, durationMs, scaleX1000);
        synchronized (lock) {
            if (destroyed || state == STATE_HIDING || state == STATE_HIDDEN) return true;
            pendingExit = exit;
            immediate = kindRaw == EXIT_INSTANT || durationMs == 0 || !areAnimatorsEnabled();
            state = immediate ? STATE_HIDDEN : STATE_HIDING;
        }
        runOnMain(() -> performHideOnMain(exit, immediate));
        return true;
    }

    public int state() {
        return state;
    }

    /**
     * Returns the latest UI-thread-cached splash geometry in logical {@code dp}.
     * Safe to invoke from arbitrary JNI worker threads without touching Android {@link View}s.
     */
    public Metrics metrics() {
        if (mainLooper != null && Looper.myLooper() == mainLooper) {
            refreshMetricsOnMain();
        }
        final Metrics snap = cachedMetrics;
        final boolean visible = state != STATE_HIDDEN;
        if (snap.visible == visible) return snap;
        return new Metrics(
                visible,
                snap.hasIconRect,
                snap.iconX,
                snap.iconY,
                snap.iconWidth,
                snap.iconHeight,
                snap.viewportWidth,
                snap.viewportHeight);
    }

    /** Computes the centered visual logo box in dp from an icon View (handling 288dp padded canvases). */
    static Metrics computeMetricsForViews(
            boolean visible,
            SplashConfig config,
            float density,
            float vpW,
            float vpH,
            View iconView) {
        if (iconView != null && iconView.getWidth() > 0 && iconView.getHeight() > 0) {
            final int[] loc = new int[2];
            iconView.getLocationInWindow(loc);
            final float viewW = iconView.getWidth() / density;
            final float viewH = iconView.getHeight() / density;
            final float centerX = (loc[0] / density) + viewW * 0.5f;
            final float centerY = (loc[1] / density) + viewH * 0.5f;
            final float visualSize = config.imageWidthDp > 0
                    ? Math.min(config.imageWidthDp, Math.min(viewW, viewH))
                    : Math.min(viewW, viewH);
            return new Metrics(
                    visible,
                    true,
                    centerX - visualSize * 0.5f,
                    centerY - visualSize * 0.5f,
                    visualSize,
                    visualSize,
                    vpW,
                    vpH);
        }
        if (visible && config.hasSplash && config.imageWidthDp > 0 && vpW > 0f && vpH > 0f) {
            final float w = config.imageWidthDp;
            return new Metrics(visible, true, (vpW - w) * 0.5f, (vpH - w) * 0.5f, w, w, vpW, vpH);
        }
        return new Metrics(visible, false, 0f, 0f, 0f, 0f, vpW, vpH);
    }

    /** Cleans up pre-draw/layout hooks, running animators, and any mounted splash view. */
    public void destroy() {
        runOnMain(() -> {
            final Animator anim;
            final SplashLegacyOverlay legacy;
            final Object splashView;
            final Runnable safety;
            synchronized (lock) {
                destroyed = true;
                state = STATE_HIDDEN;
                anim = activeAnimator;
                activeAnimator = null;
                legacy = legacyOverlay;
                legacyOverlay = null;
                splashView = activeSplashScreenView;
                activeSplashScreenView = null;
                safety = safetyFinishRunnable;
                safetyFinishRunnable = null;
            }
            if (safety != null && mainHandler != null) mainHandler.removeCallbacks(safety);
            detachPreDrawListenerOnMain();
            detachLayoutObserverOnMain();
            if (anim != null) anim.cancel();
            if (legacy != null) SplashLegacyOverlay.removeFromParent(legacy.root);
            if (splashView != null && sdkInt >= 31) removeApi31SplashView(splashView);
            refreshMetricsOnMain();
        });
    }

    private Activity activity() {
        return activityRef != null ? activityRef.get() : null;
    }

    private static View resolveRootView(Activity activity) {
        final View content = activity.findViewById(android.R.id.content);
        if (content != null) return content;
        return activity.getWindow() != null ? activity.getWindow().getDecorView() : null;
    }

    private static Metrics computeInitialMetrics(Activity activity, SplashConfig config, boolean visible) {
        if (activity == null) return new Metrics(visible, false, 0f, 0f, 0f, 0f, 0f, 0f);
        final DisplayMetrics dm = activity.getResources().getDisplayMetrics();
        final float density = (dm != null && Float.isFinite(dm.density) && dm.density > 0f) ? dm.density : 1f;
        final float vpW = dm != null && dm.widthPixels > 0 ? dm.widthPixels / density : 0f;
        final float vpH = dm != null && dm.heightPixels > 0 ? dm.heightPixels / density : 0f;
        return computeMetricsForViews(visible, config, density, vpW, vpH, null);
    }

    private void refreshMetricsOnMain() {
        final boolean visible = state != STATE_HIDDEN;
        final Activity activity = activity();
        if (activity == null) {
            cachedMetrics = new Metrics(visible, false, 0f, 0f, 0f, 0f, 0f, 0f);
            return;
        }
        final DisplayMetrics dm = activity.getResources().getDisplayMetrics();
        final float density = (dm != null && Float.isFinite(dm.density) && dm.density > 0f) ? dm.density : 1f;
        float vpW = 0f;
        float vpH = 0f;
        final View root = resolveRootView(activity);
        if (root != null && root.getWidth() > 0 && root.getHeight() > 0) {
            vpW = root.getWidth() / density;
            vpH = root.getHeight() / density;
        } else if (dm != null && dm.widthPixels > 0 && dm.heightPixels > 0) {
            vpW = dm.widthPixels / density;
            vpH = dm.heightPixels / density;
        }
        View iconView = null;
        synchronized (lock) {
            if (sdkInt >= 31 && activeSplashScreenView != null) {
                iconView = extractApi31IconView(activeSplashScreenView);
            } else if (legacyOverlay != null) {
                iconView = legacyOverlay.iconView;
            }
        }
        cachedMetrics = computeMetricsForViews(visible, config, density, vpW, vpH, iconView);
    }

    private void installLayoutObserverOnMain(Activity activity) {
        final View root = resolveRootView(activity);
        if (root == null) return;
        final View.OnLayoutChangeListener listener =
                (v, l, t, r, b, ol, ot, or_, ob) -> refreshMetricsOnMain();
        synchronized (lock) {
            layoutChangeListener = listener;
            layoutHostViewRef = new WeakReference<>(root);
        }
        root.addOnLayoutChangeListener(listener);
    }

    private void detachLayoutObserverOnMain() {
        final View.OnLayoutChangeListener listener;
        final View hostView;
        synchronized (lock) {
            listener = layoutChangeListener;
            hostView = layoutHostViewRef != null ? layoutHostViewRef.get() : null;
            layoutChangeListener = null;
            layoutHostViewRef = null;
        }
        if (listener != null && hostView != null) {
            hostView.removeOnLayoutChangeListener(listener);
        }
    }

    private boolean areAnimatorsEnabled() {
        final Boolean ov = animatorsEnabledOverride;
        if (ov != null) return ov;
        return sdkInt < 26 || ValueAnimator.areAnimatorsEnabled();
    }

    private void runOnMain(Runnable action) {
        if (mainLooper == null || Looper.myLooper() == mainLooper) {
            action.run();
        } else if (mainHandler != null) {
            mainHandler.post(action);
        } else {
            action.run();
        }
    }

    private void attachApi31(Activity activity) {
        final View content = resolveRootView(activity);
        if (content != null && content.getViewTreeObserver() != null) {
            final ViewTreeObserver.OnPreDrawListener listener = () -> {
                refreshMetricsOnMain();
                final boolean keepHolding;
                synchronized (lock) {
                    keepHolding = !destroyed
                            && state == STATE_VISIBLE
                            && (config.holdManual || autoHidePrevented || !firstFrameCommitted);
                }
                if (!keepHolding) {
                    detachPreDrawListenerOnMain();
                    return true;
                }
                return false;
            };
            synchronized (lock) {
                preDrawListener = listener;
                preDrawHostViewRef = new WeakReference<>(content);
            }
            content.getViewTreeObserver().addOnPreDrawListener(listener);
        }
        try {
            installApi31ExitListener(activity);
        } catch (Throwable ignored) {
            // Environments without an active system SplashScreen stay functional.
        }
    }

    private void installApi31ExitListener(Activity activity) {
        if (Build.VERSION.SDK_INT < 31) return;
        final android.window.SplashScreen splashScreen = activity.getSplashScreen();
        if (splashScreen == null) return;
        splashScreen.setOnExitAnimationListener(splashScreenView -> {
            final PendingExit exit;
            final boolean shouldRunNow;
            synchronized (lock) {
                if (destroyed) {
                    removeApi31SplashView(splashScreenView);
                    return;
                }
                activeSplashScreenView = splashScreenView;
                exit = pendingExit;
                shouldRunNow = exit != null || state != STATE_VISIBLE;
            }
            refreshMetricsOnMain();
            if (shouldRunNow) {
                final PendingExit eff = exit != null ? exit : new PendingExit(EXIT_INSTANT, 0, 0);
                final boolean immediate =
                        eff.kind == EXIT_INSTANT || eff.durationMs == 0 || !areAnimatorsEnabled();
                runApi31ExitOnMain(splashScreenView, eff, immediate);
            }
        });
    }

    private void performHideOnMain(PendingExit exit, boolean immediate) {
        detachPreDrawListenerOnMain();
        final Object splashView;
        final SplashLegacyOverlay legacy;
        synchronized (lock) {
            if (destroyed) return;
            splashView = activeSplashScreenView;
            legacy = legacyOverlay;
        }
        if (sdkInt >= 31) {
            if (splashView != null) {
                runApi31ExitOnMain(splashView, exit, immediate);
            } else if (!immediate) {
                scheduleSafetyFinish(exit.durationMs);
            } else {
                refreshMetricsOnMain();
            }
            return;
        }
        if (legacy == null) {
            if (!immediate) scheduleSafetyFinish(exit.durationMs);
            else finishHidden();
            return;
        }
        if (immediate) {
            SplashLegacyOverlay.removeFromParent(legacy.root);
            synchronized (lock) {
                if (legacyOverlay == legacy) legacyOverlay = null;
            }
            finishHidden();
            return;
        }
        final View scaleTarget = legacy.iconView != null ? legacy.iconView : legacy.root;
        final Animator anim = SplashLegacyOverlay.startExitAnimation(
                legacy.root, scaleTarget, exit.kind, exit.durationMs, exit.scaleX1000, () -> {
                    SplashLegacyOverlay.removeFromParent(legacy.root);
                    synchronized (lock) {
                        if (legacyOverlay == legacy) legacyOverlay = null;
                        activeAnimator = null;
                    }
                    finishHidden();
                });
        synchronized (lock) {
            activeAnimator = anim;
        }
    }

    private void runApi31ExitOnMain(Object rawSplashView, PendingExit exit, boolean immediate) {
        if (Build.VERSION.SDK_INT < 31 || !(rawSplashView instanceof SplashScreenView)) {
            finishHidden();
            return;
        }
        final SplashScreenView splashView = (SplashScreenView) rawSplashView;
        cancelSafetyFinish();
        if (immediate) {
            removeApi31SplashView(splashView);
            synchronized (lock) {
                if (activeSplashScreenView == splashView) activeSplashScreenView = null;
            }
            finishHidden();
            return;
        }
        final View iconView = splashView.getIconView();
        final Animator anim = SplashLegacyOverlay.startExitAnimation(
                splashView,
                iconView != null ? iconView : splashView,
                exit.kind,
                exit.durationMs,
                exit.scaleX1000,
                () -> {
                    removeApi31SplashView(splashView);
                    synchronized (lock) {
                        if (activeSplashScreenView == splashView) activeSplashScreenView = null;
                        activeAnimator = null;
                    }
                    finishHidden();
                });
        synchronized (lock) {
            activeAnimator = anim;
        }
    }

    private void scheduleSafetyFinish(int durationMs) {
        if (mainHandler == null) {
            finishHidden();
            return;
        }
        final Runnable task = () -> {
            synchronized (lock) {
                if (destroyed || activeSplashScreenView != null || activeAnimator != null) return;
                safetyFinishRunnable = null;
            }
            finishHidden();
        };
        synchronized (lock) {
            if (safetyFinishRunnable != null) mainHandler.removeCallbacks(safetyFinishRunnable);
            safetyFinishRunnable = task;
        }
        mainHandler.postDelayed(task, Math.max(0L, durationMs) + SAFETY_FINISH_MARGIN_MS);
    }

    private void cancelSafetyFinish() {
        final Runnable task;
        synchronized (lock) {
            task = safetyFinishRunnable;
            safetyFinishRunnable = null;
        }
        if (task != null && mainHandler != null) mainHandler.removeCallbacks(task);
    }

    private void finishHidden() {
        synchronized (lock) {
            state = STATE_HIDDEN;
        }
        if (config.hasSplash) {
            runOnMain(this::clearSplashWindowBackgroundOnMain);
        }
        refreshMetricsOnMain();
    }

    private void clearSplashWindowBackgroundOnMain() {
        final Activity activity = activity();
        if (activity == null) return;
        final Window window = activity.getWindow();
        if (window == null) return;
        // Replace `@drawable/nv_splash_layer` (which holds the centered launch icon) with a solid
        // color once the splash finishes hiding so the launch icon cannot bleed through behind
        // transparent or overscrolling views.
        window.setBackgroundDrawable(
                new ColorDrawable(SplashLegacyOverlay.resolveBackgroundColor(activity, config)));
    }

    private void detachPreDrawListenerOnMain() {
        final ViewTreeObserver.OnPreDrawListener listener;
        final View hostView;
        synchronized (lock) {
            listener = preDrawListener;
            hostView = preDrawHostViewRef != null ? preDrawHostViewRef.get() : null;
            preDrawListener = null;
            preDrawHostViewRef = null;
        }
        if (listener != null && hostView != null) {
            final ViewTreeObserver vto = hostView.getViewTreeObserver();
            if (vto != null && vto.isAlive()) vto.removeOnPreDrawListener(listener);
        }
    }

    private static View extractApi31IconView(Object rawSplashView) {
        return (Build.VERSION.SDK_INT >= 31 && rawSplashView instanceof SplashScreenView)
                ? ((SplashScreenView) rawSplashView).getIconView()
                : null;
    }

    private static void removeApi31SplashView(Object rawSplashView) {
        if (Build.VERSION.SDK_INT >= 31 && rawSplashView instanceof SplashScreenView) {
            try {
                ((SplashScreenView) rawSplashView).remove();
            } catch (Throwable ignored) {
                // Already detached.
            }
        }
    }
}
