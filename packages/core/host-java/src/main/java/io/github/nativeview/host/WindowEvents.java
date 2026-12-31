package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;

/**
 * The {@code NV_SERVICE_WINDOW} push events every Java / Kotlin host sends (keyboard insets,
 * safe-area insets, display cutout, appearance, host environment), and the host-environment report that follows
 * a component registry.
 */
public final class WindowEvents {
    private WindowEvents() {}

    /** Consumes a borrowed payload synchronously (e.g. {@code HostIngress::pushHostEvent}). */
    @FunctionalInterface
    public interface Sink {
        void push(int serviceId, int eventId, byte[] payload);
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

    /** Edge flushness tolerance (dp) when masking display corners for an embedded surface. */
    public static final float DISPLAY_CORNER_EDGE_TOLERANCE_DP = 1.0f;

    /**
     * Encodes the 20-byte little-endian {@code NV_EVENT_WINDOW_DISPLAY_CORNERS} payload
     * ({@code top_left, top_right, bottom_right, bottom_left: f32}, {@code continuous: u32} in
     * {@code 0..=1}), sanitizing non-finite, negative, and {@code -0.0f} radii to {@code +0.0f}.
     */
    public static byte[] encodeDisplayCorners(float tl, float tr, float br, float bl, boolean continuous) {
        final byte[] out = new byte[NvAbi.WINDOW_DISPLAY_CORNERS_BYTES];
        writeDisplayCorners(out, tl, tr, br, bl, continuous);
        return out;
    }

    /**
     * Masks {@code rawTlTrBrBl} display corner radii (in dp) for a surface at
     * {@code (sx, sy, sw, sh)} inside a {@code (winW, winH)} window, zeroing any corner whose two
     * adjacent surface edges are not both flush with the window edges within
     * {@value #DISPLAY_CORNER_EDGE_TOLERANCE_DP} dp. Safe when {@code rawTlTrBrBl == outTlTrBrBl}.
     */
    public static void maskDisplayCornersForSurface(
            float[] rawTlTrBrBl,
            float winW,
            float winH,
            float sx,
            float sy,
            float sw,
            float sh,
            float[] outTlTrBrBl) {
        if (outTlTrBrBl == null || outTlTrBrBl.length < 4) return;
        if (rawTlTrBrBl == null
                || rawTlTrBrBl.length < 4
                || !Float.isFinite(winW)
                || !Float.isFinite(winH)
                || !Float.isFinite(sx)
                || !Float.isFinite(sy)
                || !Float.isFinite(sw)
                || !Float.isFinite(sh)
                || winW <= 0f
                || winH <= 0f
                || sw <= 0f
                || sh <= 0f) {
            outTlTrBrBl[0] = 0f;
            outTlTrBrBl[1] = 0f;
            outTlTrBrBl[2] = 0f;
            outTlTrBrBl[3] = 0f;
            return;
        }
        final float right = sx + sw;
        final float bottom = sy + sh;
        if (!Float.isFinite(right) || !Float.isFinite(bottom)) {
            outTlTrBrBl[0] = 0f;
            outTlTrBrBl[1] = 0f;
            outTlTrBrBl[2] = 0f;
            outTlTrBrBl[3] = 0f;
            return;
        }
        final float tl = sanitizeRadius(rawTlTrBrBl[0]);
        final float tr = sanitizeRadius(rawTlTrBrBl[1]);
        final float br = sanitizeRadius(rawTlTrBrBl[2]);
        final float bl = sanitizeRadius(rawTlTrBrBl[3]);
        final boolean atLeft = Math.abs(sx) <= DISPLAY_CORNER_EDGE_TOLERANCE_DP;
        final boolean atTop = Math.abs(sy) <= DISPLAY_CORNER_EDGE_TOLERANCE_DP;
        final boolean atRight = Math.abs(right - winW) <= DISPLAY_CORNER_EDGE_TOLERANCE_DP;
        final boolean atBottom = Math.abs(bottom - winH) <= DISPLAY_CORNER_EDGE_TOLERANCE_DP;
        outTlTrBrBl[0] = (atTop && atLeft) ? tl : 0f;
        outTlTrBrBl[1] = (atTop && atRight) ? tr : 0f;
        outTlTrBrBl[2] = (atBottom && atRight) ? br : 0f;
        outTlTrBrBl[3] = (atBottom && atLeft) ? bl : 0f;
    }

    private static float sanitizeRadius(float v) {
        return Float.isFinite(v) && v > 0f ? v : 0f;
    }

    private static void writeDisplayCorners(byte[] out, float tl, float tr, float br, float bl, boolean continuous) {
        writeF32(out, NvAbi.DISPLAY_CORNER_RADII_OFFSET_TOP_LEFT, sanitizeRadius(tl));
        writeF32(out, NvAbi.DISPLAY_CORNER_RADII_OFFSET_TOP_RIGHT, sanitizeRadius(tr));
        writeF32(out, NvAbi.DISPLAY_CORNER_RADII_OFFSET_BOTTOM_RIGHT, sanitizeRadius(br));
        writeF32(out, NvAbi.DISPLAY_CORNER_RADII_OFFSET_BOTTOM_LEFT, sanitizeRadius(bl));
        writeLe(out, NvAbi.DISPLAY_CORNER_RADII_OFFSET_CONTINUOUS, continuous ? 1L : 0L, 4);
    }

    /** Publishes only the appearance traits that changed, using the same window ingress as insets. */
    public static final class AppearancePublisher {
        private final Sink sink;
        private final Record scheme = new Record(NvAbi.EVENT_WINDOW_COLOR_SCHEME, NvAbi.WINDOW_COLOR_SCHEME_BYTES);
        private final Record contrast = new Record(NvAbi.EVENT_WINDOW_HIGH_CONTRAST, NvAbi.WINDOW_HIGH_CONTRAST_BYTES);
        private final Record textScale = new Record(NvAbi.EVENT_WINDOW_TEXT_SCALE, NvAbi.WINDOW_TEXT_SCALE_BYTES);

        public AppearancePublisher(Sink sink) {
            this.sink = sink;
        }

        /** Returns whether the caller needs to flush a frame. Traits precede the same tick. */
        public boolean sync(boolean dark, boolean highContrast) {
            return colorScheme(dark) | contrast(highContrast);
        }

        /** Syncs color scheme, high contrast, and dynamic text scale before the same tick. */
        public boolean sync(boolean dark, boolean highContrast, float scale) {
            return colorScheme(dark) | contrast(highContrast) | textScale(scale);
        }

        public boolean colorScheme(boolean dark) {
            return scheme.pushWord(sink, dark ? NvRuntimeAbi.COLOR_SCHEME_DARK : NvRuntimeAbi.COLOR_SCHEME_LIGHT);
        }

        public boolean contrast(boolean highContrast) {
            return contrast.pushWord(sink, highContrast ? 1 : 0);
        }

        /** Publishes the sanitized OS text scale multiplier (`[0.5, 3.5]`), ignoring non-finite or non-positive values. */
        public boolean textScale(float scale) {
            if (!Float.isFinite(scale) || scale <= 0f) return false;
            final float clamped = Math.max(0.5f, Math.min(3.5f, scale));
            return textScale.pushWord(sink, Float.floatToRawIntBits(clamped));
        }
    }

    /**
     * Inset pushes to one {@link Sink}. Each writes what the OS reported into its generated ABI
     * record and is skipped when the bytes did not change; the runtime cleans the values and
     * derives the display cutout. Reuses its buffers: no allocation per IME animation frame.
     */
    public static final class InsetsPublisher {
        private final Sink sink;
        private final Record keyboard = new Record(NvAbi.EVENT_WINDOW_KEYBOARD_INSETS, NvAbi.SIZEOF_KEYBOARD_INSETS);
        private final Record safeArea = new Record(NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS, NvAbi.SIZEOF_SAFE_AREA_INSETS);
        private final Record cutout =
                new Record(NvAbi.EVENT_WINDOW_DISPLAY_CUTOUT_REPORT, NvAbi.SIZEOF_DISPLAY_CUTOUT_REPORT);
        private final Record displayCorners =
                new Record(NvAbi.EVENT_WINDOW_DISPLAY_CORNERS, NvAbi.SIZEOF_DISPLAY_CORNER_RADII);

        public InsetsPublisher(Sink sink) {
            this.sink = sink;
        }

        /**
         * Pushes the keyboard occluding {@code heightDp} of the surface (hidden when
         * {@code visible} is false), with the window's {@code SOFT_INPUT_ADJUST_RESIZE} mode.
         */
        public void keyboard(float heightDp, boolean visible, int durationMs, boolean osAdjustsResize) {
            final byte[] out = keyboard.next;
            writeF32(out, NvAbi.KEYBOARD_INSETS_OFFSET_HEIGHT, visible ? heightDp : 0f);
            writeU16(out, NvAbi.KEYBOARD_INSETS_OFFSET_ANIMATION_DURATION_MS, Math.max(0, Math.min(0xFFFF, durationMs)));
            writeU16(out, NvAbi.KEYBOARD_INSETS_OFFSET_FLAGS, (visible ? NvAbi.KEYBOARD_INSET_FLAG_VISIBLE : 0)
                    | (osAdjustsResize ? NvAbi.KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE : 0));
            keyboard.push(sink);
        }

        public void safeArea(float topDp, float rightDp, float bottomDp, float leftDp) {
            final byte[] out = safeArea.next;
            writeF32(out, NvAbi.SAFE_AREA_INSETS_OFFSET_TOP, topDp);
            writeF32(out, NvAbi.SAFE_AREA_INSETS_OFFSET_RIGHT, rightDp);
            writeF32(out, NvAbi.SAFE_AREA_INSETS_OFFSET_BOTTOM, bottomDp);
            writeF32(out, NvAbi.SAFE_AREA_INSETS_OFFSET_LEFT, leftDp);
            safeArea.push(sink);
        }

        /**
         * Pushes the cutout rectangles of a window, in dp. {@code window} holds the insets
         * {@code top, right, bottom, left}, then {@code width, height} of the window, then
         * {@code x, y, width, height} of the surface in it; {@code rects} holds {@code x, y, width,
         * height} of each of the {@code rectCount} rectangles.
         */
        public void displayCutout(float[] window, int flags, int rectCount, float[] rects) {
            final byte[] out = cutout.next;
            java.util.Arrays.fill(out, (byte) 0);
            for (int i = 0; i < WINDOW_FIELDS; i++) writeF32(out, NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_SAFE_TOP + i * 4, window[i]);
            writeU16(out, NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_FLAGS, flags);
            out[NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_SOURCE] = (byte) NvAbi.DISPLAY_CUTOUT_SOURCE_RECTS;
            final int count = Math.max(0, Math.min(rectCount, NvAbi.DISPLAY_CUTOUT_MAX_RECTS));
            writeLe(out, NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_RECT_COUNT, count, 4);
            for (int i = 0; i < count; i++) {
                final int at = NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_RECTS + i * NvAbi.SIZEOF_DISPLAY_CUTOUT_RECT;
                for (int f = 0; f < 4; f++) writeF32(out, at + NvAbi.DISPLAY_CUTOUT_RECT_OFFSET_X + f * 4, rects[i * 4 + f]);
            }
            cutout.push(sink);
        }

        /**
         * Pushes physical display corner radii (dp) and continuity ({@code NV_EVENT_WINDOW_DISPLAY_CORNERS}),
         * deduplicating against the last pushed payload with zero steady-state allocation.
         */
        public void displayCorners(float tl, float tr, float br, float bl, boolean continuous) {
            writeDisplayCorners(displayCorners.next, tl, tr, br, bl, continuous);
            displayCorners.push(sink);
        }

        /** Forgets the last payloads, so the next of each is pushed (e.g. after a density change). */
        public void reset() {
            keyboard.sent = false;
            safeArea.sent = false;
            cutout.sent = false;
            displayCorners.sent = false;
        }
    }

    /** Length of the {@code window} argument of {@link InsetsPublisher#displayCutout}. */
    public static final int WINDOW_FIELDS =
            (NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_FLAGS - NvAbi.DISPLAY_CUTOUT_REPORT_OFFSET_SAFE_TOP) / 4;

    /** One window record: the bytes being written and the last ones pushed. */
    private static final class Record {
        final int event;
        byte[] next;
        byte[] last;
        boolean sent;

        Record(int event, int size) {
            this.event = event;
            next = new byte[size];
            last = new byte[size];
        }

        boolean pushWord(Sink sink, int value) {
            writeLe(next, 0, value, next.length);
            return push(sink);
        }

        boolean push(Sink sink) {
            if (sent && java.util.Arrays.equals(last, next)) return false;
            final byte[] scratch = last;
            last = next;
            next = scratch;
            sent = true;
            sink.push(NvAbi.SERVICE_WINDOW, event, last);
            return true;
        }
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
