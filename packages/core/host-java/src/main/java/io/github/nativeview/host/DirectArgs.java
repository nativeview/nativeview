package io.github.nativeview.host;

import java.nio.ByteBuffer;
import java.util.Arrays;

/**
 * Thread-local stack of reusable direct buffers staging the arguments of generated JNI
 * {@code (ByteBuffer, int)} calls. A call takes {@link #mark}, stages each argument, and restores
 * the mark in {@code finally}: native code borrows the staged bytes until it returns, so a nested
 * call made from a synchronous callback must stage above them instead of overwriting them.
 * Steady-state calls allocate nothing.
 */
public final class DirectArgs {
    private static final ThreadLocal<DirectArgs> CURRENT = ThreadLocal.withInitial(DirectArgs::new);

    private DirectScratch[] slots = new DirectScratch[4];
    private int top;

    private DirectArgs() {}

    /** The calling thread's argument stack. */
    public static DirectArgs current() {
        return CURRENT.get();
    }

    /** The current stack height, to be passed to {@link #release}. */
    public int mark() {
        return top;
    }

    /** Frees every buffer staged since {@code mark}. */
    public void release(int mark) {
        top = mark;
    }

    /** Copies {@code bytes} into {@code [0 .. limit())} of the returned buffer. */
    public ByteBuffer stage(byte[] bytes) {
        return bytes.length == 0 ? HybridRuntime.EMPTY_DIRECT_BUFFER : next().of(bytes);
    }

    /** Encodes {@code s} once as strict UTF-8 into {@code [0 .. limit())} of the returned buffer. */
    public ByteBuffer stage(CharSequence s) {
        return s.length() == 0 ? HybridRuntime.EMPTY_DIRECT_BUFFER : next().of(s);
    }

    /** Copies the bytes written to {@code w} into {@code [0 .. limit())} of the returned buffer. */
    public ByteBuffer stage(WireCodec.Writer w) {
        final int n = w.size();
        return n == 0 ? HybridRuntime.EMPTY_DIRECT_BUFFER : next().of(w.backingArray(), 0, n);
    }

    private DirectScratch next() {
        if (top == slots.length) slots = Arrays.copyOf(slots, top * 2);
        DirectScratch s = slots[top];
        if (s == null) {
            s = new DirectScratch();
            slots[top] = s;
        }
        top++;
        return s;
    }
}
