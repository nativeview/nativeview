package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;

/**
 * Little-endian payloads of the {@code NV_SERVICE_WINDOW} push events every Java / Kotlin host
 * sends (keyboard insets, safe-area insets, host environment), and the host-environment report
 * that follows a component registry.
 */
public final class WindowEvents {
    private WindowEvents() {}

    /** Destination of {@code (service, event, payload)} host pushes (e.g. {@code HostIngress::pushHostEvent}). */
    @FunctionalInterface
    public interface Sink {
        void push(int serviceId, int eventId, byte[] payload);
    }

    /** Encodes the {@code NvAbi.WINDOW_KEYBOARD_INSETS_BYTES} payload into {@code out}; a zero height clears the visible flag. */
    public static void encodeKeyboardInsets(float heightDp, int durationMs, int flags, byte[] out) {
        final float h = nonNegative(heightDp);
        writeF32(out, 0, h);
        writeU16(out, 4, Math.max(0, Math.min(0xFFFF, durationMs)));
        writeU16(out, 6, h > 0f ? flags : (flags & ~NvAbi.KEYBOARD_INSET_FLAG_VISIBLE));
    }

    /** Encodes the {@code NvAbi.WINDOW_SAFE_AREA_INSETS_BYTES} payload into {@code out} (negative / non-finite edges become 0). */
    public static void encodeSafeAreaInsets(float topDp, float rightDp, float bottomDp, float leftDp, byte[] out) {
        writeF32(out, 0, nonNegative(topDp));
        writeF32(out, 4, nonNegative(rightDp));
        writeF32(out, 8, nonNegative(bottomDp));
        writeF32(out, 12, nonNegative(leftDp));
    }

    /**
     * Encodes the {@code NV_EVENT_WINDOW_HOST_ENVIRONMENT} payload: {@code toolkit}
     * ({@code NvAbi.HOST_TOOLKIT_*}) and the realized table keys (keys past
     * {@code NvAbi.HOST_ENVIRONMENT_MAX_TABLES} are dropped).
     */
    public static byte[] encodeHostEnvironment(int toolkit, long[] tableKeys) {
        final int count = Math.min(tableKeys.length, NvAbi.HOST_ENVIRONMENT_MAX_TABLES);
        final byte[] out = new byte[NvAbi.HOST_ENVIRONMENT_HEADER_BYTES + count * 8];
        writeLe(out, 0, toolkit, 4);
        writeLe(out, 4, count, 4);
        for (int i = 0; i < count; i++) writeLe(out, NvAbi.HOST_ENVIRONMENT_HEADER_BYTES + i * 8, tableKeys[i], 8);
        return out;
    }

    /**
     * Reports {@code toolkit} and the table keys of every leaf in {@code registry} to {@code sink}
     * now and again whenever the registered key set changes, until the returned handle is closed.
     */
    public static SlotRegistry.Subscription reportHostEnvironment(int toolkit, SlotRegistry<?> registry, Sink sink) {
        final Runnable push = () -> sink.push(NvAbi.SERVICE_WINDOW, NvAbi.EVENT_WINDOW_HOST_ENVIRONMENT,
                encodeHostEnvironment(toolkit, registry.tableKeys()));
        push.run();
        return registry.onKeysChanged(push);
    }

    private static float nonNegative(float v) {
        return Float.isFinite(v) && v > 0f ? v : 0f;
    }

    private static void writeU16(byte[] dst, int off, int v) {
        writeLe(dst, off, v, 2);
    }

    private static void writeF32(byte[] dst, int off, float v) {
        writeLe(dst, off, Float.floatToRawIntBits(v), 4);
    }

    private static void writeLe(byte[] dst, int off, long v, int bytes) {
        for (int i = 0; i < bytes; i++) dst[off + i] = (byte) (v >>> (8 * i));
    }
}
