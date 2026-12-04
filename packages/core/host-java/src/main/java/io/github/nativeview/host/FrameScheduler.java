package io.github.nativeview.host;

/**
 * Platform frame/timer pacing callback driven by {@link RuntimeSurface} from
 * {@link NativeRuntime#tickEx} outcomes ({@code TICK_DEMAND_NEXT_FRAME},
 * {@code TICK_DEMAND_AFTER_MS}, {@code TICK_DEMAND_IDLE}).
 */
public interface FrameScheduler {
    /** Schedules one coalesced tick on the next display frame (e.g. Android {@code Choreographer}). */
    void postNextFrame(Runnable task);

    /** Schedules one cancellable tick after at least {@code delayMs} milliseconds (e.g. {@code Handler.postDelayed}). */
    void postDelayed(Runnable task, long delayMs);

    /** Cancels any pending next-frame or delayed tick so an idle surface burns 0% CPU. */
    void cancel();
}
