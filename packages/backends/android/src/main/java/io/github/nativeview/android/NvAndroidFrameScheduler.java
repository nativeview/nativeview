package io.github.nativeview.android;

import android.content.Context;
import android.os.Build;
import android.os.Handler;
import android.os.PerformanceHintManager;
import android.os.Process;
import android.view.Choreographer;
import android.view.Display;
import android.view.View;
import android.view.WindowManager;

import io.github.nativeview.host.FrameScheduler;

import java.lang.ref.WeakReference;

/**
 * Shared Android {@link FrameScheduler} pacing {@code NEXT_FRAME} via {@link Choreographer} and
 * {@code AFTER_MS} via {@link Handler} (used by both pure-Android Views and Jetpack Compose hosts).
 *
 * <p>During active {@code NEXT_FRAME} bursts, lazily activates an API 31+ ADPF
 * {@link PerformanceHintManager.Session} (reporting per-frame work durations) and requests API 35+
 * {@link View#REQUESTED_FRAME_RATE_CATEGORY_HIGH}; immediately tears both down when returning to
 * {@code AFTER_MS} or {@code IDLE} for zero idle power drain.
 */
public final class NvAndroidFrameScheduler implements FrameScheduler {
    static final long DEFAULT_FRAME_BUDGET_NANOS = 16_666_666L;

    /** Pluggable OS performance/frame-rate hint sink (real Android ADPF+VRR in prod, spy in tests). */
    interface FrameHintBridge {
        void setBurstActive(boolean highRate, long targetFrameNanos);
        void reportWorkDurationNanos(long actualWorkNanos);
    }

    private final Handler mainHandler;
    private final FrameHintBridge hintBridge;
    private Runnable pendingFrame;
    private Runnable pendingDelayed;
    private boolean burstActive;
    private boolean inFrameCallback;
    private final Choreographer.FrameCallback frameCb = this::onFrame;

    private void onFrame(long frameTimeNanos) {
        final Runnable task = pendingFrame;
        pendingFrame = null;
        if (task == null) return;
        inFrameCallback = true;
        final long startNs = System.nanoTime();
        try {
            task.run();
        } finally {
            inFrameCallback = false;
            final long actualNs = Math.max(1L, System.nanoTime() - startNs);
            if (hintBridge != null && burstActive) {
                hintBridge.reportWorkDurationNanos(actualNs);
            }
            if (pendingFrame == null) {
                setBurstActive(false);
            }
        }
    }

    public NvAndroidFrameScheduler(Handler mainHandler) {
        this(mainHandler, (FrameHintBridge) null);
    }

    public NvAndroidFrameScheduler(Handler mainHandler, Context context) {
        this(mainHandler, context != null ? new AndroidHintBridge(context) : null);
    }

    NvAndroidFrameScheduler(Handler mainHandler, FrameHintBridge hintBridge) {
        this.mainHandler = mainHandler;
        this.hintBridge = hintBridge;
    }

    /** Attaches a host {@link View} weakly for API 35+ frame-rate category hints (zero leaks). */
    public void attachFrameRateTarget(View view) {
        if (hintBridge instanceof AndroidHintBridge) {
            ((AndroidHintBridge) hintBridge).attachView(view);
        }
    }

    /** Converts a display refresh rate in Hz into a nanosecond frame budget (clamped `[1, 1000]` Hz). */
    static long targetFrameNanosForRefreshRate(float refreshHz) {
        if (!Float.isFinite(refreshHz) || refreshHz < 1f) return DEFAULT_FRAME_BUDGET_NANOS;
        final double clamped = Math.min(1000.0, refreshHz);
        return Math.max(1_000_000L, (long) (1_000_000_000.0 / clamped));
    }

    /** Resolves the active display's frame budget in nanoseconds (falls back to 60 Hz when unavailable). */
    static long resolveDisplayFrameBudgetNanos(View view, Context context) {
        Display display = view != null ? view.getDisplay() : null;
        if (display == null && context != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            try { display = context.getDisplay(); } catch (UnsupportedOperationException ignored) {}
        }
        if (display == null && context != null) {
            final WindowManager wm = context.getSystemService(WindowManager.class);
            if (wm != null) display = readLegacyDefaultDisplay(wm);
        }
        return display != null ? targetFrameNanosForRefreshRate(display.getRefreshRate()) : DEFAULT_FRAME_BUDGET_NANOS;
    }

    @SuppressWarnings("deprecation")
    private static Display readLegacyDefaultDisplay(WindowManager wm) {
        return wm.getDefaultDisplay();
    }

    @Override
    public void postNextFrame(Runnable task) {
        cancelCallbacksOnly();
        pendingFrame = task;
        setBurstActive(true);
        Choreographer.getInstance().postFrameCallback(frameCb);
    }

    @Override
    public void postDelayed(Runnable task, long delayMs) {
        cancel();
        final Runnable wrapped = () -> {
            pendingDelayed = null;
            task.run();
        };
        pendingDelayed = wrapped;
        mainHandler.postDelayed(wrapped, Math.max(1L, delayMs));
    }

    @Override
    public void cancel() {
        cancelCallbacksOnly();
        if (!inFrameCallback) {
            setBurstActive(false);
        }
    }

    private void cancelCallbacksOnly() {
        if (pendingFrame != null) {
            Choreographer.getInstance().removeFrameCallback(frameCb);
            pendingFrame = null;
        }
        if (pendingDelayed != null) {
            mainHandler.removeCallbacks(pendingDelayed);
            pendingDelayed = null;
        }
    }

    private void setBurstActive(boolean active) {
        if (burstActive == active) return;
        burstActive = active;
        if (hintBridge != null) {
            final long targetNs = active && hintBridge instanceof AndroidHintBridge
                    ? ((AndroidHintBridge) hintBridge).resolveTargetFrameNanos()
                    : DEFAULT_FRAME_BUDGET_NANOS;
            hintBridge.setBurstActive(active, targetNs);
        }
    }

    private static final class AndroidHintBridge implements FrameHintBridge {
        private final Context appContext;
        private WeakReference<View> targetView;
        private Object adpfSession; // PerformanceHintManager.Session on API 31+

        AndroidHintBridge(Context context) {
            final Context app = context.getApplicationContext();
            this.appContext = app != null ? app : context;
        }

        void attachView(View view) {
            this.targetView = view != null ? new WeakReference<>(view) : null;
        }

        long resolveTargetFrameNanos() {
            return resolveDisplayFrameBudgetNanos(targetView != null ? targetView.get() : null, appContext);
        }

        @Override
        public void setBurstActive(boolean highRate, long targetFrameNanos) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                updateAdpfSession(highRate, targetFrameNanos);
            }
            if (Build.VERSION.SDK_INT >= 35) {
                final View v = targetView != null ? targetView.get() : null;
                if (v != null) {
                    v.setRequestedFrameRate(highRate
                            ? View.REQUESTED_FRAME_RATE_CATEGORY_HIGH
                            : View.REQUESTED_FRAME_RATE_CATEGORY_DEFAULT);
                }
            }
        }

        @Override
        public void reportWorkDurationNanos(long actualWorkNanos) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && adpfSession != null) {
                ((PerformanceHintManager.Session) adpfSession).reportActualWorkDuration(actualWorkNanos);
            }
        }

        private void updateAdpfSession(boolean highRate, long targetFrameNanos) {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return;
            if (highRate) {
                if (adpfSession == null) {
                    final PerformanceHintManager mgr = appContext.getSystemService(PerformanceHintManager.class);
                    if (mgr != null) {
                        adpfSession = mgr.createHintSession(new int[] { Process.myTid() }, targetFrameNanos);
                    }
                } else {
                    ((PerformanceHintManager.Session) adpfSession).updateTargetWorkDuration(targetFrameNanos);
                }
            } else if (adpfSession != null) {
                ((PerformanceHintManager.Session) adpfSession).close();
                adpfSession = null;
            }
        }
    }
}
