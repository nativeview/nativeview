package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvSceneFacts;

/**
 * The in-flight presses of the close-request keys ({@link NvSceneFacts#isCloseRequestKey},
 * [INV:close-request-single-path]): whether a host consumes each press and whether its UP is
 * forwarded at all. Every first DOWN of a close key starts a press, and so does a repeat with no
 * press in flight (its first DOWN went elsewhere: the repeat is the press's first DOWN here, its UP
 * is paired with it); whether it is consumed is
 * decided there, from the {@code close_target} scene fact, and kept for its repeats and its UP (the
 * overlay is closed by the time the UP arrives). An UP without a recorded DOWN (its DOWN went
 * elsewhere, or the platform already synthesized the whole press) is dropped: never forwarded,
 * never consumed. Other keys pass through untracked. The host forwards every DOWN, and every UP
 * {@link #up} answers {@link #UP_FORWARD} for. Allocation-free.
 */
public final class CloseKeyPress {
    /** {@link #up} bit: forward the UP (its DOWN was recorded, or it is no close key). */
    public static final int UP_FORWARD = 1;
    /** {@link #up} bit: the host consumes the UP (its press was consumed). */
    public static final int UP_CONSUMED = 2;

    /** Bit {@code i}: the press of close key {@code i} is in flight / consumed. */
    private int inFlight;
    private int consumed;

    private static int bit(String key) {
        final int i = NvSceneFacts.closeRequestKeyIndex(key);
        return i < 0 ? 0 : 1 << i;
    }

    /** A DOWN of {@code key}; {@code closeTarget} is the last frame's fact. Returns whether it is consumed. */
    public boolean down(String key, boolean repeat, int closeTarget) { return down(key, repeat, closeTarget, false); }

    /** A DOWN of {@code key}; consumed on first DOWN iff {@code closeTarget != 0 || appConsumed}. */
    public boolean down(String key, boolean repeat, int closeTarget, boolean appConsumed) {
        final int b = bit(key);
        if (b != 0 && (!repeat || (inFlight & b) == 0)) {
            inFlight |= b;
            consumed = (closeTarget != 0 || appConsumed) ? consumed | b : consumed & ~b;
        }
        return (inFlight & consumed & b) != 0;
    }

    /**
     * The UP of {@code key}: {@link #UP_FORWARD} iff its DOWN was recorded (or it is no close
     * key), plus {@link #UP_CONSUMED} iff its press was consumed.
     */
    public int up(String key) {
        final int b = bit(key);
        if (b == 0) return UP_FORWARD;
        if ((inFlight & b) == 0) return 0;
        final int verdict = UP_FORWARD | ((consumed & b) != 0 ? UP_CONSUMED : 0);
        inFlight &= ~b;
        consumed &= ~b;
        return verdict;
    }
}
