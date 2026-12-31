package io.github.nativeview.host;

import java.lang.management.ManagementFactory;

/** Per-thread allocated-bytes probe ({@code com.sun.management.ThreadMXBean}, HotSpot and OpenJ9). */
final class Alloc {
    private Alloc() {}

    private static final com.sun.management.ThreadMXBean BEAN =
            (com.sun.management.ThreadMXBean) ManagementFactory.getThreadMXBean();

    /** Escape sink so the probe's self-check allocation cannot be optimized away. */
    static volatile Object sink;

    /** {@code true} when the JVM really counts allocations (a 1 MiB array must register). */
    static boolean supported() {
        return bytes(() -> sink = new byte[1 << 20]) >= 1 << 20;
    }

    /**
     * Bytes the current thread allocates in one run of {@code body} (the probe itself is subtracted), the least of a few
     * runs: when the JVM swaps compiled code in the middle of a run, it allocates a few bytes of its own on this thread.
     */
    static long bytes(Runnable body) {
        long least = Long.MAX_VALUE;
        for (int run = 0; run < 5 && least > 0; run++) least = Math.min(least, bytesOnce(body));
        return least;
    }

    private static long bytesOnce(Runnable body) {
        final long id = Thread.currentThread().getId();
        final long probe0 = BEAN.getThreadAllocatedBytes(id);
        final long probe1 = BEAN.getThreadAllocatedBytes(id);
        final long before = BEAN.getThreadAllocatedBytes(id);
        body.run();
        return BEAN.getThreadAllocatedBytes(id) - before - (probe1 - probe0);
    }
}
