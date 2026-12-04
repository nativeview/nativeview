package io.github.nativeview.android;

import android.os.Handler;
import android.view.Choreographer;

import io.github.nativeview.host.FrameScheduler;

/**
 * Shared Android {@link FrameScheduler} pacing {@code NEXT_FRAME} via {@link Choreographer} and
 * {@code AFTER_MS} via {@link Handler} (used by both pure-Android Views and Jetpack Compose hosts).
 */
public final class NvAndroidFrameScheduler implements FrameScheduler {
    private final Handler mainHandler;
    private Runnable pendingFrame;
    private Runnable pendingDelayed;
    private final Choreographer.FrameCallback frameCb = frameTimeNanos -> {
        final Runnable task = pendingFrame;
        pendingFrame = null;
        if (task != null) task.run();
    };

    public NvAndroidFrameScheduler(Handler mainHandler) {
        this.mainHandler = mainHandler;
    }

    @Override
    public void postNextFrame(Runnable task) {
        cancel();
        pendingFrame = task;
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
        if (pendingFrame != null) {
            Choreographer.getInstance().removeFrameCallback(frameCb);
            pendingFrame = null;
        }
        if (pendingDelayed != null) {
            mainHandler.removeCallbacks(pendingDelayed);
            pendingDelayed = null;
        }
    }
}
