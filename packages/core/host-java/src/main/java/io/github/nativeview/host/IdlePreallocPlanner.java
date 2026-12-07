package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvViewPreallocPolicy;

import java.util.ArrayDeque;
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.function.LongSupplier;

/**
 * Shared idle-time native view preallocation scheduler and bounded FIFO {@link ViewPool}.
 *
 * <p>Mirrors {@code nv::host::IdlePreallocPlanner} / {@code ViewPool} in {@code host-cxx} using
 * single-sourced default limits from {@link NvViewPreallocPolicy}, with zero Android framework
 * dependencies so the policy unit-tests directly on the JVM.
 */
public final class IdlePreallocPlanner {
    /** Native view categories eligible for bounded idle-time preallocation. */
    public enum Kind {
        CONTAINER,
        TEXT,
        SCROLL;

        public static final int COUNT = 3;
        private static final Kind[] VALUES = values();

        static Kind at(int index) { return VALUES[index]; }
    }

    /** Bounded pool capacities and inter-frame idle slack limits. */
    public static final class PreallocBudget {
        public final int maxContainers;
        public final int maxTexts;
        public final int maxScrolls;
        public final long minIdleSlackNs;
        public final int maxItemsPerSlice;

        public PreallocBudget(
                int maxContainers,
                int maxTexts,
                int maxScrolls,
                long minIdleSlackNs,
                int maxItemsPerSlice) {
            this.maxContainers = Math.max(0, maxContainers);
            this.maxTexts = Math.max(0, maxTexts);
            this.maxScrolls = Math.max(0, maxScrolls);
            this.minIdleSlackNs = Math.max(0L, minIdleSlackNs);
            this.maxItemsPerSlice = Math.max(0, maxItemsPerSlice);
        }

        /** Default budget generated from {@code VIEW_PREALLOC_POLICY}. */
        public static PreallocBudget defaults() {
            return new PreallocBudget(
                    NvViewPreallocPolicy.PREALLOC_MAX_CONTAINERS,
                    NvViewPreallocPolicy.PREALLOC_MAX_TEXTS,
                    NvViewPreallocPolicy.PREALLOC_MAX_SCROLLS,
                    NvViewPreallocPolicy.PREALLOC_MIN_IDLE_SLACK_NS,
                    NvViewPreallocPolicy.PREALLOC_MAX_ITEMS_PER_SLICE);
        }

        public int cap(Kind kind) {
            if (kind == null) return 0;
            switch (kind) {
                case CONTAINER: return maxContainers;
                case TEXT: return maxTexts;
                case SCROLL: return maxScrolls;
                default: return 0;
            }
        }
    }

    private PreallocBudget budget;
    private final int[] pooled = new int[Kind.COUNT];
    private boolean paused;
    private int sliceAllocated;
    private int rrCursor;

    public IdlePreallocPlanner() { this(PreallocBudget.defaults()); }

    public IdlePreallocPlanner(PreallocBudget budget) {
        this.budget = budget != null ? budget : PreallocBudget.defaults();
    }

    public PreallocBudget budget() { return budget; }

    public void setBudget(PreallocBudget budget) {
        this.budget = budget != null ? budget : PreallocBudget.defaults();
    }

    public boolean isPaused() { return paused; }
    public int sliceAllocated() { return sliceAllocated; }

    public int target(Kind kind) { return paused || kind == null ? 0 : budget.cap(kind); }
    public int pooledCount(Kind kind) { return kind == null ? 0 : pooled[kind.ordinal()]; }
    public int totalPooled() { return pooled[0] + pooled[1] + pooled[2]; }

    public boolean needsPrealloc() {
        return !paused && (pooled[0] < budget.maxContainers
                || pooled[1] < budget.maxTexts
                || pooled[2] < budget.maxScrolls);
    }

    public void beginSlice() { sliceAllocated = 0; }

    /**
     * Returns {@code true} when a prior frame overran {@code frameBudgetNs} and less than one
     * quiet frame budget has elapsed since {@code lastFrameEndNs}.
     */
    public static boolean isInOverrunCooldown(
            long nowNs, long lastFrameStartNs, long lastFrameEndNs, long frameBudgetNs) {
        if (frameBudgetNs <= 0L) return true;
        final long frameDuration = lastFrameEndNs - lastFrameStartNs;
        if (frameDuration < frameBudgetNs) return false;
        return (nowNs - lastFrameEndNs) < frameBudgetNs;
    }

    /**
     * Returns {@code true} when active, at least one pool is below target, the per-slice cap has
     * not been reached, and remaining frame budget {@code >= minIdleSlackNs}.
     */
    public boolean shouldAllocateNext(long elapsedNs, long frameBudgetNs) {
        if (paused || !needsPrealloc()) return false;
        if (budget.maxItemsPerSlice <= 0 || sliceAllocated >= budget.maxItemsPerSlice) return false;
        if (elapsedNs < 0L) elapsedNs = 0L;
        if (frameBudgetNs <= 0L || elapsedNs >= frameBudgetNs) return false;
        return (frameBudgetNs - elapsedNs) >= budget.minIdleSlackNs;
    }

    /** Picks the next needy {@link Kind} in round-robin priority order if slack and slice cap allow. */
    public Kind nextKindToPrealloc(long elapsedNs, long frameBudgetNs) {
        if (!shouldAllocateNext(elapsedNs, frameBudgetNs)) return null;
        return pickRoundRobin();
    }

    /** Picks the next needy {@link Kind} in round-robin priority order if active and within slice cap. */
    public Kind nextKindToPrealloc() {
        if (paused || !needsPrealloc()) return null;
        if (budget.maxItemsPerSlice <= 0 || sliceAllocated >= budget.maxItemsPerSlice) return null;
        return pickRoundRobin();
    }

    /** Records one idle-preallocated view (counts against both pool cap and current slice cap). */
    public boolean recordPreallocated(Kind kind) {
        if (paused || kind == null || sliceAllocated >= budget.maxItemsPerSlice) return false;
        final int idx = kind.ordinal();
        if (pooled[idx] >= budget.cap(kind)) return false;
        pooled[idx]++;
        sliceAllocated++;
        return true;
    }

    /** Records one recycled pristine view without consuming the current idle slice cap. */
    public boolean recordPooled(Kind kind) {
        if (paused || kind == null) return false;
        final int idx = kind.ordinal();
        if (pooled[idx] >= budget.cap(kind)) return false;
        pooled[idx]++;
        return true;
    }

    /** Records that one preallocated view was acquired. */
    public boolean recordAcquired(Kind kind) {
        if (kind == null) return false;
        final int idx = kind.ordinal();
        if (pooled[idx] <= 0) return false;
        pooled[idx]--;
        return true;
    }

    /** Clears targets/counts and pauses preallocation until {@link #resumeAfterMemoryPressure()}. */
    public void onMemoryPressure() {
        paused = true;
        pooled[0] = pooled[1] = pooled[2] = 0;
        sliceAllocated = 0;
    }

    public void resumeAfterMemoryPressure() {
        paused = false;
        sliceAllocated = 0;
    }

    /** Resets live pooled counts while preserving pause state. */
    public void clear() {
        pooled[0] = pooled[1] = pooled[2] = 0;
        sliceAllocated = 0;
    }

    private Kind pickRoundRobin() {
        for (int offset = 0; offset < Kind.COUNT; offset++) {
            final int idx = (rrCursor + offset) % Kind.COUNT;
            final Kind kind = Kind.at(idx);
            if (pooled[idx] < budget.cap(kind)) {
                rrCursor = (idx + 1) % Kind.COUNT;
                return kind;
            }
        }
        return null;
    }

    /** Bounded per-{@link Kind} FIFO pool of pristine native views driven by {@link IdlePreallocPlanner}. */
    public static final class ViewPool<T> {
        private final IdlePreallocPlanner planner;
        private final ArrayDeque<T> containers = new ArrayDeque<>();
        private final ArrayDeque<T> texts = new ArrayDeque<>();
        private final ArrayDeque<T> scrolls = new ArrayDeque<>();

        public ViewPool() { this(PreallocBudget.defaults()); }
        public ViewPool(PreallocBudget budget) { this.planner = new IdlePreallocPlanner(budget); }

        public IdlePreallocPlanner planner() { return planner; }
        public int size(Kind kind) { return kind == null ? 0 : queue(kind).size(); }
        public int totalSize() { return containers.size() + texts.size() + scrolls.size(); }
        public boolean isEmpty() { return totalSize() == 0; }
        public boolean needsPrealloc() { return planner.needsPrealloc(); }

        /** Enqueues one freshly preallocated view (counts against current idle slice cap). */
        public boolean preallocate(Kind kind, T view) {
            if (view == null || !planner.recordPreallocated(kind)) return false;
            queue(kind).addLast(view);
            return true;
        }

        /** Enqueues one clean view into the bounded FIFO pool without consuming idle slice budget. */
        public boolean recycle(Kind kind, T view) {
            if (view == null || !planner.recordPooled(kind)) return false;
            queue(kind).addLast(view);
            return true;
        }

        /** Acquires the oldest pooled view of {@code kind} (FIFO), or {@code null} when empty. */
        public T acquire(Kind kind) {
            if (kind == null) return null;
            final ArrayDeque<T> q = queue(kind);
            final T out = q.pollFirst();
            if (out != null) planner.recordAcquired(kind);
            return out;
        }

        /**
         * Runs one bounded idle preallocation slice within {@code frameBudgetNs}, stopping as soon
         * as remaining slack drops below {@code minIdleSlackNs}, slice cap is hit, or pools fill.
         */
        public int runIdleSlice(
                long frameBudgetNs,
                LongSupplier clockNs,
                Function<Kind, T> factory) {
            return runIdleSlice(frameBudgetNs, clockNs, factory, clockNs.getAsLong());
        }

        /** Runs one bounded idle slice measuring elapsed time from {@code sliceOriginNs}. */
        public int runIdleSlice(
                long frameBudgetNs,
                LongSupplier clockNs,
                Function<Kind, T> factory,
                long sliceOriginNs) {
            planner.beginSlice();
            int allocated = 0;
            for (;;) {
                final long cur = clockNs.getAsLong();
                final long elapsed = cur >= sliceOriginNs ? (cur - sliceOriginNs) : 0L;
                final Kind kind = planner.nextKindToPrealloc(elapsed, frameBudgetNs);
                if (kind == null) break;
                final T view = factory.apply(kind);
                if (view == null || !preallocate(kind, view)) break;
                allocated++;
            }
            return allocated;
        }

        /** Drops every pooled view (optionally notifying {@code onDrop}) and resets live counts. */
        public int drain(Consumer<T> onDrop) {
            int dropped = 0;
            for (int i = 0; i < Kind.COUNT; i++) {
                final ArrayDeque<T> q = queue(Kind.at(i));
                while (!q.isEmpty()) {
                    final T v = q.pollFirst();
                    if (onDrop != null && v != null) onDrop.accept(v);
                    dropped++;
                }
            }
            planner.clear();
            return dropped;
        }

        public int drain() {
            final int dropped = totalSize();
            containers.clear();
            texts.clear();
            scrolls.clear();
            planner.clear();
            return dropped;
        }

        /** Drains every pooled view and pauses preallocation until {@link #resume()}. */
        public int onTrimMemory() {
            final int dropped = drain();
            planner.onMemoryPressure();
            return dropped;
        }

        public void resume() { planner.resumeAfterMemoryPressure(); }

        private ArrayDeque<T> queue(Kind kind) {
            switch (kind) {
                case CONTAINER: return containers;
                case TEXT: return texts;
                case SCROLL: return scrolls;
                default: return containers;
            }
        }
    }
}
