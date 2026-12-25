package io.github.nativeview.android.jni;

import java.lang.management.ManagementFactory;

/**
 * Per-thread native C++ {@code operator new} counter (backed by {@code jni/tests/alloc_counter.cpp})
 * plus JVM {@code ThreadMXBean} allocated-byte counter for desktop JNI zero-allocation guards.
 */
public final class NativeAllocCounter {
    private NativeAllocCounter() {}

    private static final com.sun.management.ThreadMXBean BEAN =
            (com.sun.management.ThreadMXBean) ManagementFactory.getThreadMXBean();

    static volatile Object sink;

    public static native long threadCount();

    public static native long threadBytes();

    public static boolean jvmSupported() {
        return jvmBytes(() -> sink = new byte[1 << 20]) >= (1 << 20);
    }

    /**
     * The JVM bytes {@code body} allocates every time: the least of up to three rounds, because the
     * JVM itself now and then allocates a few hundred bytes once on the measured thread.
     */
    public static long jvmBytes(Runnable body) {
        long least = Long.MAX_VALUE;
        for (int round = 0; round < 3 && least != 0L; round++) least = Math.min(least, measuredBytes(body));
        return least;
    }

    private static long measuredBytes(Runnable body) {
        final long id = Thread.currentThread().getId();
        final long p0 = BEAN.getThreadAllocatedBytes(id);
        final long p1 = BEAN.getThreadAllocatedBytes(id);
        final long b0 = BEAN.getThreadAllocatedBytes(id);
        body.run();
        return BEAN.getThreadAllocatedBytes(id) - b0 - (p1 - p0);
    }

    public static long cppAllocs(Runnable body) {
        final long c0 = threadCount();
        body.run();
        return threadCount() - c0;
    }

    public static long cppBytes(Runnable body) {
        final long b0 = threadBytes();
        body.run();
        return threadBytes() - b0;
    }
}
