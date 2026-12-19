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

    /** Classifies an Android cutout bounding rect (in dp) into {@code [kind, edge, cornerRadiusBits]}. */
    public static void classifyCutoutRect(
            float x, float y, float w, float h, float vw, float vh, int[] outKindEdge, float[] outRadius) {
        final float sw = nonNegative(w), sh = nonNegative(h);
        if (sw <= 0f || sh <= 0f) {
            outKindEdge[0] = NvAbi.DISPLAY_CUTOUT_KIND_NONE;
            outKindEdge[1] = NvAbi.DISPLAY_CUTOUT_EDGE_NONE;
            outRadius[0] = 0f;
            return;
        }
        final float sx = nonNegative(x), sy = nonNegative(y);
        final float dTop = sy, dLeft = sx;
        final float dRight = Math.max(0f, vw - (sx + sw));
        final float dBottom = Math.max(0f, vh - (sy + sh));
        final int edge;
        final float major, minor, gap;
        if (dTop <= dLeft && dTop <= dRight && dTop <= dBottom) {
            edge = NvAbi.DISPLAY_CUTOUT_EDGE_TOP; major = sw; minor = sh; gap = dTop;
        } else if (dLeft <= dRight && dLeft <= dBottom) {
            edge = NvAbi.DISPLAY_CUTOUT_EDGE_LEFT; major = sh; minor = sw; gap = dLeft;
        } else if (dRight <= dBottom) {
            edge = NvAbi.DISPLAY_CUTOUT_EDGE_RIGHT; major = sh; minor = sw; gap = dRight;
        } else {
            edge = NvAbi.DISPLAY_CUTOUT_EDGE_BOTTOM; major = sw; minor = sh; gap = dBottom;
        }
        final float aspect = minor > 0f ? major / minor : 1f;
        outKindEdge[1] = edge;
        if (major <= 56f && minor <= 56f && aspect <= 1.65f) {
            outKindEdge[0] = NvAbi.DISPLAY_CUTOUT_KIND_PUNCH_HOLE;
            outRadius[0] = minor * 0.5f;
        } else if (gap >= 4f && aspect >= 1.65f && major <= 180f) {
            outKindEdge[0] = NvAbi.DISPLAY_CUTOUT_KIND_DYNAMIC_ISLAND;
            outRadius[0] = minor * 0.5f;
        } else {
            outKindEdge[0] = NvAbi.DISPLAY_CUTOUT_KIND_NOTCH;
            outRadius[0] = Math.min(16f, minor * 0.4f);
        }
    }

    /**
     * Encodes an {@code NV_EVENT_WINDOW_DISPLAY_CUTOUT} payload into {@code out} (must be
     * {@code >= NvAbi.DISPLAY_CUTOUT_MAX_BYTES}). Each rect occupies 5 floats in {@code rectsF}
     * ({@code x, y, w, h, cornerRadius}) and 2 bytes in {@code rectsKindEdge} ({@code kind, edge}).
     * Returns the exact byte length written ({@code 20 + count * 24}).
     */
    public static int encodeDisplayCutout(
            float safeTop, float safeRight, float safeBottom, float safeLeft,
            int primaryKind, int flags, int rectCount, float[] rectsF, int[] rectsKindEdge, byte[] out) {
        final int clamped = Math.max(0, Math.min(NvAbi.DISPLAY_CUTOUT_MAX_RECTS, rectCount));
        int count = 0;
        for (int i = 0; i < clamped; i++) {
            final float w = nonNegative(rectsF[i * 5 + 2]);
            final float h = nonNegative(rectsF[i * 5 + 3]);
            if (w <= 0f || h <= 0f) continue;
            final int off = NvAbi.DISPLAY_CUTOUT_HEADER_BYTES + count * NvAbi.DISPLAY_CUTOUT_RECT_BYTES;
            writeF32(out, off, nonNegative(rectsF[i * 5]));
            writeF32(out, off + 4, nonNegative(rectsF[i * 5 + 1]));
            writeF32(out, off + 8, w);
            writeF32(out, off + 12, h);
            writeF32(out, off + 16, nonNegative(rectsF[i * 5 + 4]));
            out[off + 20] = (byte) rectsKindEdge[i * 2];
            out[off + 21] = (byte) rectsKindEdge[i * 2 + 1];
            out[off + 22] = 0;
            out[off + 23] = 0;
            count++;
        }
        final int effKind = (primaryKind == NvAbi.DISPLAY_CUTOUT_KIND_NONE && count > 0)
                ? (out[NvAbi.DISPLAY_CUTOUT_HEADER_BYTES + 20] & 0xFF) : primaryKind;
        writeF32(out, 0, nonNegative(safeTop));
        writeF32(out, 4, nonNegative(safeRight));
        writeF32(out, 8, nonNegative(safeBottom));
        writeF32(out, 12, nonNegative(safeLeft));
        out[16] = (byte) effKind;
        out[17] = (byte) count;
        writeU16(out, 18, flags);
        return NvAbi.DISPLAY_CUTOUT_HEADER_BYTES + count * NvAbi.DISPLAY_CUTOUT_RECT_BYTES;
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
        return reportHostEnvironment(toolkit, registry, null, sink);
    }

    /**
     * Reports {@code toolkit}, every registered leaf table key in {@code registry}, and any
     * host-level capability keys in {@code extraCaps} (e.g. {@link NvAbi#HOST_CAP_NATIVE_ZOOM_TRANSITION})
     * to {@code sink} now and whenever {@code registry}'s key set changes.
     */
    public static SlotRegistry.Subscription reportHostEnvironment(
            int toolkit, SlotRegistry<?> registry, long[] extraCaps, Sink sink) {
        final long[] caps = (extraCaps == null || extraCaps.length == 0) ? null : extraCaps.clone();
        final Runnable push = () -> sink.push(NvAbi.SERVICE_WINDOW, NvAbi.EVENT_WINDOW_HOST_ENVIRONMENT,
                encodeHostEnvironment(toolkit, mergeKeys(registry.tableKeys(), caps)));
        push.run();
        return registry.onKeysChanged(push);
    }

    private static long[] mergeKeys(long[] tableKeys, long[] extraCaps) {
        if (extraCaps == null || extraCaps.length == 0) return tableKeys;
        final long[] out = new long[tableKeys.length + extraCaps.length];
        System.arraycopy(tableKeys, 0, out, 0, tableKeys.length);
        int len = tableKeys.length;
        for (long cap : extraCaps) {
            boolean dup = false;
            for (int i = 0; i < len; i++) {
                if (out[i] == cap) { dup = true; break; }
            }
            if (!dup) out[len++] = cap;
        }
        return len == out.length ? out : java.util.Arrays.copyOf(out, len);
    }

    /**
     * Keyboard and safe-area inset pushes to one {@link Sink}, each sent only when its encoded
     * payload changed. Reuses its buffers: no allocation per IME animation frame.
     */
    public static final class InsetsPublisher {
        private final Sink sink;
        private final byte[] keyboard = new byte[NvAbi.WINDOW_KEYBOARD_INSETS_BYTES];
        private final byte[] lastKeyboard = new byte[NvAbi.WINDOW_KEYBOARD_INSETS_BYTES];
        private final byte[] safeArea = new byte[NvAbi.WINDOW_SAFE_AREA_INSETS_BYTES];
        private final byte[] lastSafeArea = new byte[NvAbi.WINDOW_SAFE_AREA_INSETS_BYTES];
        private final byte[] cutout = new byte[NvAbi.DISPLAY_CUTOUT_MAX_BYTES];
        private final byte[] lastCutout = new byte[NvAbi.DISPLAY_CUTOUT_MAX_BYTES];
        private int lastCutoutLen = -1;
        private boolean hasKeyboard;
        private boolean hasSafeArea;

        public InsetsPublisher(Sink sink) {
            this.sink = sink;
        }

        /**
         * Pushes the keyboard occluding {@code heightDp} of the surface (hidden when
         * {@code visible} is false), with the window's {@code SOFT_INPUT_ADJUST_RESIZE} mode.
         */
        public void keyboard(float heightDp, boolean visible, int durationMs, boolean osAdjustsResize) {
            final int flags = (visible ? NvAbi.KEYBOARD_INSET_FLAG_VISIBLE : 0)
                    | (osAdjustsResize ? NvAbi.KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE : 0);
            encodeKeyboardInsets(visible ? heightDp : 0f, durationMs, flags, keyboard);
            if (hasKeyboard && java.util.Arrays.equals(lastKeyboard, keyboard)) return;
            System.arraycopy(keyboard, 0, lastKeyboard, 0, keyboard.length);
            hasKeyboard = true;
            sink.push(NvAbi.SERVICE_WINDOW, NvAbi.EVENT_WINDOW_KEYBOARD_INSETS, keyboard);
        }

        public void safeArea(float topDp, float rightDp, float bottomDp, float leftDp) {
            encodeSafeAreaInsets(topDp, rightDp, bottomDp, leftDp, safeArea);
            if (hasSafeArea && java.util.Arrays.equals(lastSafeArea, safeArea)) return;
            System.arraycopy(safeArea, 0, lastSafeArea, 0, safeArea.length);
            hasSafeArea = true;
            sink.push(NvAbi.SERVICE_WINDOW, NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS, safeArea);
        }

        /** Pushes a deduplicated {@code NV_EVENT_WINDOW_DISPLAY_CUTOUT} payload. */
        public void displayCutout(
                float safeTop, float safeRight, float safeBottom, float safeLeft,
                int primaryKind, int flags, int rectCount, float[] rectsF, int[] rectsKindEdge) {
            final int len = encodeDisplayCutout(
                    safeTop, safeRight, safeBottom, safeLeft, primaryKind, flags, rectCount, rectsF, rectsKindEdge, cutout);
            if (lastCutoutLen == len) {
                boolean same = true;
                for (int i = 0; i < len; i++) {
                    if (lastCutout[i] != cutout[i]) { same = false; break; }
                }
                if (same) return;
            }
            System.arraycopy(cutout, 0, lastCutout, 0, len);
            lastCutoutLen = len;
            sink.push(NvAbi.SERVICE_WINDOW, NvAbi.EVENT_WINDOW_DISPLAY_CUTOUT, java.util.Arrays.copyOf(cutout, len));
        }

        /** Forgets the last payloads, so the next of each is pushed (e.g. after a density change). */
        public void reset() {
            hasKeyboard = false;
            hasSafeArea = false;
            lastCutoutLen = -1;
        }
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
