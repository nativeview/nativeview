package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import java.util.ArrayDeque;

/** Behavioral tests for {@link FrameScheduler} demand routing and {@link RuntimeSurface#clampTickSeconds}. */
final class FrameSchedulerTest {
    private FrameSchedulerTest() {}

    static void run(Check c) {
        c.that(RuntimeSurface.clampTickSeconds(0L) == 0f, "clamp zero");
        c.that(RuntimeSurface.clampTickSeconds(-5_000_000L) == 0f, "clamp negative");
        c.eq(Math.round(RuntimeSurface.clampTickSeconds(16_000_000L) * 1000f), 16L, "clamp 16ms");
        c.that(RuntimeSurface.clampTickSeconds(500_000_000L) == RuntimeSurface.MAX_TICK_SECONDS, "clamp caps at 0.1s");
        c.that(RuntimeSurface.MAX_TICK_SECONDS == 0.1f, "max tick seconds is 0.1");

        final int[] nextFrames = {0};
        final int[] delayed = {0};
        final long[] lastDelayMs = {-1L};
        final int[] cancels = {0};
        final Runnable[] lastTask = {null};
        final FrameScheduler recorder = new FrameScheduler() {
            @Override
            public void postNextFrame(Runnable task) {
                nextFrames[0]++;
                lastTask[0] = task;
            }

            @Override
            public void postDelayed(Runnable task, long delayMs) {
                delayed[0]++;
                lastDelayMs[0] = delayMs;
                lastTask[0] = task;
            }

            @Override
            public void cancel() {
                cancels[0]++;
                lastTask[0] = null;
            }
        };
        final Runnable noop = () -> {};

        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME, 0, recorder, noop);
        c.eq(nextFrames[0], 1L, "next frame posted");
        c.eq(delayed[0], 0L, "no delayed yet");
        c.eq(cancels[0], 0L, "no cancel yet");

        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_AFTER_MS, 250, recorder, noop);
        c.eq(delayed[0], 1L, "delayed posted");
        c.eq(lastDelayMs[0], 250L, "delayed ms");

        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_AFTER_MS, 0, recorder, noop);
        c.eq(lastDelayMs[0], 1L, "zero delay clamped to 1ms");

        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_IDLE, 0, recorder, noop);
        c.eq(cancels[0], 1L, "idle cancels scheduler");
        c.that(lastTask[0] == null, "task cleared on idle");

        // Negative nanoTime origins and signed-long wraparound remain non-negative elapsed ms.
        c.eq(RuntimeSurface.elapsedMs(-500_000_000L, -450_000_000L), 50L, "negative origin elapsed ms");
        c.eq(RuntimeSurface.elapsedMs(Long.MAX_VALUE - 10_000_000L, Long.MIN_VALUE + 15_000_000L), 25L,
                "wraparound elapsed ms");
        c.eq(RuntimeSurface.elapsedMs(100_000_000L, 90_000_000L), 0L, "backward elapsed clamps to 0");

        // Without a FrameScheduler, NEXT_FRAME falls back to waking the owner thread instead of dropping frames.
        final int[] fallbackWakes = {0};
        final Runnable wake = () -> fallbackWakes[0]++;
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME, 0, null, noop, wake);
        c.eq(fallbackWakes[0], 1L, "null scheduler wakes on NEXT_FRAME");
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_IDLE, 0, null, noop, wake);
        c.eq(fallbackWakes[0], 1L, "null scheduler does not wake on IDLE");

        ArrayDeque<Runnable> owner = new ArrayDeque<>();
        int[] renders = {0};
        SurfaceRenderQueue queue = new SurfaceRenderQueue(owner::add, recorder, () -> renders[0]++);
        queue.wake();
        queue.wake();
        c.eq(owner.size(), 1, "coalesced owner post");
        queue.pause();
        owner.remove().run();
        queue.pause();
        queue.wake();
        c.eq(owner.size(), 0, "paused queue holds wake");
        c.eq(renders[0], 0, "late callback cannot render while paused");
        queue.resume();
        queue.resume();
        c.eq(renders[0], 1, "resume is idempotent");
        queue.schedule(NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME, 0);
        Runnable cancelled = lastTask[0];
        queue.schedule(NvRuntimeAbi.TICK_DEMAND_IDLE, 0);
        cancelled.run();
        queue.pause();
        queue.resume();
        c.eq(renders[0], 1, "idle supersedes outstanding demand");
        queue.wake();
        c.that(queue.beginRender(), "explicit render allowed while active");
        owner.remove().run();
        c.eq(renders[0], 1, "stale wake does not re-render");
        queue.pause();
        c.that(!queue.beginRender(), "detached explicit render waits for reattach");
        queue.resume();
        c.eq(renders[0], 2, "resume delivers deferred explicit render");

        renders[0] = 0;
        queue.wake();
        c.that(!queue.deferNestedRender(), "listener leaves delivery to the posted wake");
        queue.wake();
        c.eq(owner.size(), 1, "nested render preserves coalescing");
        while (!owner.isEmpty()) owner.remove().run();
        c.eq(renders[0], 1, "listener wake delivered once");
        renders[0] = 0;
        queue.wake();
        c.that(!queue.deferNestedRender(), "second nested render also deferred");
        owner.remove().run();
        c.eq(renders[0], 1, "nested render did not consume the posted wake");
        renders[0] = 0;
        queue.pause();
        c.that(!queue.deferNestedRender(), "nested render cannot run while detached");
        queue.resume();
        queue.resume();
        c.eq(renders[0], 1, "nested request retained for reattachment");
        c.that(queue.deferNestedRender(), "without an outstanding post the owner loop must continue");
        idleReply(c, queue, owner);
        boundedReplay(c, queue, owner);
    }

    private static void idleReply(Check c, SurfaceRenderQueue queue, ArrayDeque<Runnable> owner) {
        SurfaceBuffers buffers = new SurfaceBuffers(1);
        EventSink sink = writer -> buffers.writeEventBatch(writer, true, () -> {
            throw new AssertionError("deferred sends cannot dispatch inside the listener");
        });
        int[] ticks = {0}, replies = {0};
        RuntimeSurface.EmittedEventConsumer listener = batch -> {
            c.eq(sink.send(r -> r.custom(1, 1L, "reply", null)), NvRuntimeAbi.STATUS_OK, "idle send");
            c.eq(replies[0], 0, "listener is not reentered");
        };
        RuntimeSurface.RenderLoop loop = new RuntimeSurface.RenderLoop(() -> {
            if (++ticks[0] == 1) listener.onEmittedEvents(new byte[0]);
            return false; // No scene consumer. A pending initial frame alone must not spin.
        }, () -> {
            replies[0] += buffers.ring().count();
            buffers.ring().reset();
            return false;
        });
        c.that(!loop.run(queue), "idle delivery does not claim a visual frame");
        c.eq(replies[0], 1, "idle listener reply dispatched before render returns");
        c.eq(ticks[0], 1, "ignored reply needs no extra tick");
        c.that(owner.isEmpty(), "idle delivery needs no follow-up owner turn");
    }

    private static void boundedReplay(Check c, SurfaceRenderQueue queue, ArrayDeque<Runnable> owner) {
        int[] replies = {0};
        RuntimeSurface.RenderLoop loop = new RuntimeSurface.RenderLoop(() -> false, () -> {
            replies[0]++;
            return true; // An idle listener continuously sends another reply.
        });
        c.that(!loop.run(queue), "idle reply chain has no visual frames");
        c.eq(replies[0], RuntimeSurface.MAX_FRAMES_PER_RENDER, "yield after a bounded reply chain");
        c.eq(owner.size(), 1, "post remaining replies exactly once");
        while (!owner.isEmpty()) owner.remove().run();

        final int beforeClose = replies[0];
        loop.closeAfterFrame = true;
        loop.run(queue);
        c.eq(replies[0], beforeClose, "closing skips replay");
        c.that(owner.isEmpty(), "closing cannot post another turn");
    }
}
