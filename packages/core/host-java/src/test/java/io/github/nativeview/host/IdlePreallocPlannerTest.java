package io.github.nativeview.host;

import io.github.nativeview.host.IdlePreallocPlanner.Kind;
import io.github.nativeview.host.IdlePreallocPlanner.PreallocBudget;
import io.github.nativeview.host.IdlePreallocPlanner.ViewPool;
import io.github.nativeview.host.generated.NvViewPreallocPolicy;

import java.util.ArrayList;
import java.util.List;

/** Unit tests for {@link IdlePreallocPlanner} and {@link IdlePreallocPlanner.ViewPool}. */
final class IdlePreallocPlannerTest {
    private IdlePreallocPlannerTest() {}

    static void run(Check c) {
        defaultsAndSlackBudget(c);
        roundRobinAndSliceCap(c);
        memoryPressurePauseAndResume(c);
        viewPoolFifoIdleSliceAndDrain(c);
    }

    private static void defaultsAndSlackBudget(Check c) {
        final IdlePreallocPlanner p = new IdlePreallocPlanner();
        c.eq(p.budget().maxContainers, NvViewPreallocPolicy.PREALLOC_MAX_CONTAINERS, "default maxContainers");
        c.eq(p.budget().maxTexts, NvViewPreallocPolicy.PREALLOC_MAX_TEXTS, "default maxTexts");
        c.eq(p.budget().maxScrolls, NvViewPreallocPolicy.PREALLOC_MAX_SCROLLS, "default maxScrolls");
        c.eq(p.budget().minIdleSlackNs, NvViewPreallocPolicy.PREALLOC_MIN_IDLE_SLACK_NS, "default minIdleSlackNs");
        c.eq(p.budget().maxItemsPerSlice, NvViewPreallocPolicy.PREALLOC_MAX_ITEMS_PER_SLICE, "default maxItemsPerSlice");
        c.that(!p.isPaused(), "starts active");
        c.that(p.needsPrealloc(), "starts needing prealloc");

        final long budget60 = 16_666_666L;
        c.that(!IdlePreallocPlanner.isInOverrunCooldown(10_000_000L, 1_000_000L, 5_000_000L, budget60), "fast frame not in cooldown");
        c.that(IdlePreallocPlanner.isInOverrunCooldown(22_100_000L, 1_000_000L, 22_000_000L, budget60), "overrun enters cooldown");
        c.that(!IdlePreallocPlanner.isInOverrunCooldown(39_000_000L, 1_000_000L, 22_000_000L, budget60), "overrun cooldown expires");
        c.that(IdlePreallocPlanner.isInOverrunCooldown(-90_000_000L, -112_000_000L, -90_500_000L, budget60), "negative nanoTime overrun");
        c.that(IdlePreallocPlanner.isInOverrunCooldown(10_000_000L, 1_000_000L, 5_000_000L, 0L), "zero budget blocks");

        p.beginSlice();
        c.that(p.shouldAllocateNext(10_000_000L, 16_666_666L), "allows plenty of slack");
        c.that(p.shouldAllocateNext(13_666_666L, 16_666_666L), "allows exact min slack boundary");
        c.that(!p.shouldAllocateNext(13_666_667L, 16_666_666L), "rejects 1ns under min slack");
        c.that(!p.shouldAllocateNext(20_000_000L, 16_666_666L), "rejects overrun elapsed");
    }

    private static void roundRobinAndSliceCap(Check c) {
        final PreallocBudget b = new PreallocBudget(2, 2, 1, 3_000_000L, 2);
        final IdlePreallocPlanner p = new IdlePreallocPlanner(b);

        p.beginSlice();
        final Kind k0 = p.nextKindToPrealloc(0L, 16_000_000L);
        c.that(k0 == Kind.CONTAINER, "rr0 container");
        c.that(p.recordPreallocated(k0), "record k0");

        final Kind k1 = p.nextKindToPrealloc(1_000_000L, 16_000_000L);
        c.that(k1 == Kind.TEXT, "rr1 text");
        c.that(p.recordPreallocated(k1), "record k1");

        c.that(!p.shouldAllocateNext(1_500_000L, 16_000_000L), "slice cap reached");
        c.that(p.nextKindToPrealloc(1_500_000L, 16_000_000L) == null, "null at slice cap");
        c.that(!p.recordPreallocated(Kind.SCROLL), "recordPreallocated enforces slice cap");

        p.beginSlice();
        final Kind k2 = p.nextKindToPrealloc(0L, 16_000_000L);
        c.that(k2 == Kind.SCROLL, "rr2 scroll");
        c.that(p.recordPreallocated(k2), "record k2");

        final Kind k3 = p.nextKindToPrealloc(0L, 16_000_000L);
        c.that(k3 == Kind.CONTAINER, "rr3 container");
        c.that(p.recordPreallocated(k3), "record k3");

        p.beginSlice();
        final Kind k4 = p.nextKindToPrealloc(0L, 16_000_000L);
        c.that(k4 == Kind.TEXT, "rr4 text");
        c.that(p.recordPreallocated(k4), "record k4");
        c.that(!p.needsPrealloc(), "full stops needing prealloc");
        c.eq(p.totalPooled(), 5, "total pooled");
        c.that(!p.recordPreallocated(Kind.SCROLL), "over cap rejected");
    }

    private static void memoryPressurePauseAndResume(Check c) {
        final PreallocBudget b = new PreallocBudget(2, 1, 1, 3_000_000L, 4);
        final IdlePreallocPlanner p = new IdlePreallocPlanner(b);
        p.beginSlice();
        c.that(p.recordPreallocated(Kind.CONTAINER), "prealloc container");
        c.that(p.recordPreallocated(Kind.TEXT), "prealloc text");

        p.onMemoryPressure();
        c.that(p.isPaused(), "paused on pressure");
        c.eq(p.totalPooled(), 0, "cleared total on pressure");
        c.eq(p.target(Kind.CONTAINER), 0, "target zero on pressure");
        c.that(!p.needsPrealloc(), "needsPrealloc false while paused");
        c.that(!p.shouldAllocateNext(0L, 16_000_000L), "shouldAllocateNext false while paused");
        c.that(!p.recordPreallocated(Kind.CONTAINER), "record rejected while paused");

        p.resumeAfterMemoryPressure();
        c.that(!p.isPaused(), "active after resume");
        c.that(p.needsPrealloc(), "needsPrealloc true after resume");
        c.that(p.shouldAllocateNext(0L, 16_000_000L), "shouldAllocateNext true after resume");
    }

    private static void viewPoolFifoIdleSliceAndDrain(Check c) {
        final PreallocBudget b = new PreallocBudget(2, 2, 1, 3_000_000L, 2);
        final ViewPool<String> pool = new ViewPool<>(b);
        final int[] seq = {1};
        final long[] now = {1_000_000_000L};

        final int s1 = pool.runIdleSlice(16_000_000L, () -> now[0], k -> {
            now[0] += 500_000L;
            return k.name() + "#" + (seq[0]++);
        });
        c.eq(s1, 2, "slice 1 allocated");
        c.eq(pool.size(Kind.CONTAINER), 1, "slice 1 containers");
        c.eq(pool.size(Kind.TEXT), 1, "slice 1 texts");

        // Tight slack: 3.2ms left; 1 alloc consumes 0.5ms leaving 2.7ms < 3ms -> stops after 1.
        final long tightOrigin = now[0];
        now[0] += 12_800_000L;
        final int s2 = pool.runIdleSlice(16_000_000L, () -> now[0], k -> {
            now[0] += 500_000L;
            return k.name() + "#" + (seq[0]++);
        }, tightOrigin);
        c.eq(s2, 1, "tight slice allocated 1");
        c.eq(pool.size(Kind.SCROLL), 1, "tight slice scroll");

        // Fill remaining 2 views.
        final int s3 = pool.runIdleSlice(16_000_000L, () -> now[0], k -> k.name() + "#" + (seq[0]++));
        c.eq(s3, 2, "slice 3 allocated 2");
        c.that(!pool.needsPrealloc(), "pool full");
        c.eq(pool.totalSize(), 5, "total size 5");

        // FIFO acquire order on containers: CONTAINER#1 then CONTAINER#4.
        c.eq(pool.acquire(Kind.CONTAINER), "CONTAINER#1", "fifo 1");
        c.eq(pool.acquire(Kind.CONTAINER), "CONTAINER#4", "fifo 2");
        c.that(pool.acquire(Kind.CONTAINER) == null, "fifo empty");

        // Recycle clean view without touching slice cap, capped at maxContainers.
        c.that(pool.recycle(Kind.CONTAINER, "RECYCLED#A"), "recycle 1");
        c.that(pool.recycle(Kind.CONTAINER, "RECYCLED#B"), "recycle 2");
        c.that(!pool.recycle(Kind.CONTAINER, "RECYCLED#C"), "recycle over cap rejected");
        c.eq(pool.acquire(Kind.CONTAINER), "RECYCLED#A", "recycle fifo 1");

        // Trim memory drains all remaining views and pauses.
        final int trimmed = pool.onTrimMemory();
        c.eq(trimmed, 4, "trim drained 4");
        c.that(pool.isEmpty(), "empty after trim");
        c.eq(pool.runIdleSlice(16_000_000L, () -> now[0], k -> "NOPE"), 0, "paused slice allocates 0");

        // Resume, refill, and drain with callback.
        pool.resume();
        c.eq(pool.runIdleSlice(16_000_000L, () -> now[0], k -> k.name() + "#R"), 2, "resumed slice allocates 2");
        final List<String> dropped = new ArrayList<>();
        c.eq(pool.drain(dropped::add), 2, "drain callback count");
        c.eq(dropped.size(), 2, "drain callback items");
        c.that(pool.isEmpty(), "empty after drain");
    }
}
