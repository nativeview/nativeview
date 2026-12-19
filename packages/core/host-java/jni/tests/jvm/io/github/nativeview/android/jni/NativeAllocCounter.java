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

    public static long jvmBytes(Runnable body) {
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
