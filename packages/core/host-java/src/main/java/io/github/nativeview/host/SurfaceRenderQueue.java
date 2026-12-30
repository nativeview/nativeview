package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import java.util.concurrent.Executor;

/**
 * Coalesces runtime wakes and frame-clock demand for one surface. Only {@link #wake} can run off
 * the owner thread. A detached owner may discard posted callbacks without discarding the work.
 */
public final class SurfaceRenderQueue {
    private final Executor owner;
    private final Runnable render;
    private final Runnable posted = this::runPosted;
    private final Runnable tick = this::runTick;
    private final Runnable fallback = this::wake;
    private FrameScheduler scheduler;
    private boolean scheduled;
    private boolean paused;
    private boolean pending;

    public SurfaceRenderQueue(Executor owner, FrameScheduler scheduler, Runnable render) {
        this.owner = owner;
        this.scheduler = scheduler;
        this.render = render;
    }

    /** Never hold the queue lock across an executor or a render: either may call back inline. */
    public void wake() {
        synchronized (this) {
            if (pending) return;
            pending = true;
            if (paused) return;
        }
        owner.execute(posted);
    }

    private void runPosted() {
        synchronized (this) {
            // An explicit render, detach or a newer tick may already have consumed this wake.
            if (paused || !pending) return;
            pending = false;
        }
        render.run();
    }

    /** Return true if no owner callback remains and the running loop must handle this request. */
    synchronized boolean deferNestedRender() {
        if (paused) pending = true;
        return !pending;
    }

    /** Only an admitted render can consume a posted wake. A detached request survives until resume. */
    synchronized boolean beginRender() {
        pending = paused;
        return !paused;
    }

    private void runTick() {
        if (!scheduled) return;
        scheduled = false;
        render.run();
    }

    void setScheduler(FrameScheduler next) {
        cancelTick();
        scheduler = next;
    }

    private void cancelTick() {
        scheduled = false;
        if (scheduler != null) scheduler.cancel();
    }

    /** Apply the latest native demand, superseding any previous frame or timer. */
    public void schedule(int demand, int delayMs) {
        scheduled = demand == NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME || demand == NvRuntimeAbi.TICK_DEMAND_AFTER_MS;
        if (paused) {
            if (scheduled) wake();
            scheduled = false;
            return;
        }
        RuntimeSurface.dispatchTickDemand(demand, delayMs, scheduler, tick, fallback);
    }

    /** Suspend posting before the host removes its callbacks. Wakes during detachment accumulate once. */
    public void pause() {
        synchronized (this) {
            paused = true;
            pending |= scheduled;
        }
        cancelTick();
    }

    /** Re-evaluate the runtime clock once if work was interrupted, including expired deadlines. */
    public void resume() {
        synchronized (this) {
            if (!paused) return;
            paused = false;
            if (!pending) return;
            pending = false;
        }
        render.run();
    }
}
