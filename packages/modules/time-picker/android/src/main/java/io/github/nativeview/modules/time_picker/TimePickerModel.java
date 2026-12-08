package io.github.nativeview.modules.time_picker;

import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.time_picker.generated.NvTimePickerPolicy;
import io.github.nativeview.modules.time_picker.generated.NvTimePickerTables;

import java.util.Calendar;

/**
 * Pure Java wall-clock seconds math, 12h/24h display + ISO-8601 formatting/parsing, row decoder,
 * and single-source {@link NvTimePickerPolicy} helpers for {@code nv.time_picker}, shared by
 * Android Views and Jetpack Compose.
 */
public final class TimePickerModel {
    public static final int TIME_NONE = -1;
    public static final int MAX_TIME_SECONDS = 86_399;
    public static final int DEFAULT_STEP_SECONDS = 60;
    public static final int TIME_PAYLOAD_NONE = -1; // 0xFFFF_FFFF unsigned
    public static final float DISABLED_OPACITY =
            NvTimePickerPolicy.TIME_PICKER_DISABLED_ALPHA_PCT / 100f;

    private final int value;
    private final int min;
    private final int max;
    private final int stepSeconds;
    private final boolean use24h;
    private final boolean disabled;
    private final String placeholder;
    private final String label;
    private final boolean hasTint;
    private final int tintRgba;

    private TimePickerModel(
            int value,
            int min,
            int max,
            int stepSeconds,
            boolean use24h,
            boolean disabled,
            String placeholder,
            String label,
            boolean hasTint,
            int tintRgba) {
        this.value = value;
        this.min = min;
        this.max = max;
        this.stepSeconds = stepSeconds;
        this.use24h = use24h;
        this.disabled = disabled;
        this.placeholder = placeholder;
        this.label = label;
        this.hasTint = hasTint;
        this.tintRgba = tintRgba;
    }

    /** Normalizes {@code stepSeconds}, replacing {@code 0} with {@link #DEFAULT_STEP_SECONDS}. */
    public static long normalizeStepSeconds(int stepSeconds) {
        final long unsigned = Integer.toUnsignedLong(stepSeconds);
        return unsigned == 0L ? DEFAULT_STEP_SECONDS : unsigned;
    }

    /** Returns {@code true} when {@code stepSeconds} implies seconds granularity. */
    public static boolean showsSeconds(int stepSeconds) {
        return (normalizeStepSeconds(stepSeconds) % 60L) != 0L;
    }

    /** Packs {@code (hour, minute, second)} into seconds since midnight, or {@link #TIME_NONE}. */
    public static int packTime(int hour, int minute, int second) {
        if (hour < 0 || hour >= 24 || minute < 0 || minute >= 60 || second < 0 || second >= 60) {
            return TIME_NONE;
        }
        return hour * 3600 + minute * 60 + second;
    }

    /** Unpacks seconds since midnight ({@code 0..=86399}) into {@code [hour, minute, second]}. */
    public static int[] unpackTime(int secs) {
        if (secs < 0 || secs > MAX_TIME_SECONDS) return null;
        return new int[] {secs / 3600, (secs % 3600) / 60, secs % 60};
    }

    /** Returns {@code true} when {@code secs} is within {@code 0..=86399}. */
    public static boolean isValidTime(int secs) {
        return secs >= 0 && secs <= MAX_TIME_SECONDS;
    }

    /** Normalizes {@code (min, max)} into valid ordered bounds {@code [lo, hi]} ({@code -1} = unbounded). */
    public static int[] normalizeBounds(int min, int max) {
        final int lo = isValidTime(min) ? min : TIME_NONE;
        final int hi = isValidTime(max) ? max : TIME_NONE;
        if (lo != TIME_NONE && hi != TIME_NONE && lo > hi) {
            return new int[] {hi, lo};
        }
        return new int[] {lo, hi};
    }

    /** Clamps {@code secs} to normalized {@code [min, max]}, returning {@link #TIME_NONE} if invalid. */
    public static int clampTime(int secs, int min, int max) {
        if (!isValidTime(secs)) return TIME_NONE;
        final int[] bounds = normalizeBounds(min, max);
        int out = secs;
        if (bounds[0] != TIME_NONE && out < bounds[0]) out = bounds[0];
        if (bounds[1] != TIME_NONE && out > bounds[1]) out = bounds[1];
        return out;
    }

    /** Steps {@code current} by {@code deltaSteps * normalizeStepSeconds(stepSeconds)} within bounds. */
    public static Integer stepTimeSeconds(int current, int min, int max, int stepSeconds, int deltaSteps) {
        if (deltaSteps == 0) return null;
        final int[] bounds = normalizeBounds(min, max);
        final int lo = bounds[0];
        final int hi = bounds[1];
        final int effLo = lo != TIME_NONE ? lo : 0;
        final int effHi = hi != TIME_NONE ? hi : MAX_TIME_SECONDS;
        if (!isValidTime(current)) {
            final int seed = lo != TIME_NONE ? lo : (hi != TIME_NONE ? hi : 0);
            return clampTime(seed, lo, hi);
        }
        final long step = normalizeStepSeconds(stepSeconds);
        final long base = clampTime(current, lo, hi);
        final int clamped;
        if (deltaSteps > 0) {
            final long room = (long) effHi - base;
            clamped = (step > room || (long) deltaSteps > room / step)
                    ? effHi
                    : (int) (base + (long) deltaSteps * step);
        } else {
            final long room = base - (long) effLo;
            final long mag = -(long) deltaSteps;
            clamped = (step > room || mag > room / step)
                    ? effLo
                    : (int) (base - mag * step);
        }
        return clamped == current ? null : clamped;
    }

    /** Formats valid seconds since midnight as ISO-8601 {@code "HH:MM"} or {@code "HH:MM:SS"}. */
    public static String formatIsoTime(int secs, boolean includeSeconds) {
        final int[] hms = unpackTime(secs);
        if (hms == null) return null;
        final char[] buf = new char[includeSeconds ? 8 : 5];
        buf[0] = (char) ('0' + hms[0] / 10);
        buf[1] = (char) ('0' + hms[0] % 10);
        buf[2] = ':';
        buf[3] = (char) ('0' + hms[1] / 10);
        buf[4] = (char) ('0' + hms[1] % 10);
        if (includeSeconds) {
            buf[5] = ':';
            buf[6] = (char) ('0' + hms[2] / 10);
            buf[7] = (char) ('0' + hms[2] % 10);
        }
        return new String(buf);
    }

    /** Formats valid seconds since midnight in 24-hour or 12-hour ({@code "H:MM AM"}) form. */
    public static String formatDisplayTime(int secs, boolean use24h, boolean includeSeconds) {
        final int[] hms = unpackTime(secs);
        if (hms == null) return null;
        final int h = hms[0];
        final int m = hms[1];
        final int s = hms[2];
        final StringBuilder sb = new StringBuilder(11);
        if (use24h) {
            sb.append((char) ('0' + h / 10)).append((char) ('0' + h % 10));
        } else {
            final int h12 = (h % 12 == 0) ? 12 : (h % 12);
            if (h12 >= 10) sb.append((char) ('0' + h12 / 10));
            sb.append((char) ('0' + h12 % 10));
        }
        sb.append(':').append((char) ('0' + m / 10)).append((char) ('0' + m % 10));
        if (includeSeconds) {
            sb.append(':').append((char) ('0' + s / 10)).append((char) ('0' + s % 10));
        }
        if (!use24h) {
            sb.append(' ').append(h >= 12 ? 'P' : 'A').append('M');
        }
        return sb.toString();
    }

    /** Parses strict ISO-8601 {@code "HH:MM"} or {@code "HH:MM:SS"} into seconds, or {@link #TIME_NONE}. */
    public static int parseIsoTime(String s) {
        if (s == null || (s.length() != 5 && s.length() != 8) || s.charAt(2) != ':') {
            return TIME_NONE;
        }
        final int h0 = digit(s.charAt(0));
        final int h1 = digit(s.charAt(1));
        final int m0 = digit(s.charAt(3));
        final int m1 = digit(s.charAt(4));
        if ((h0 | h1 | m0 | m1) < 0) return TIME_NONE;
        int second = 0;
        if (s.length() == 8) {
            if (s.charAt(5) != ':') return TIME_NONE;
            final int s0 = digit(s.charAt(6));
            final int s1 = digit(s.charAt(7));
            if ((s0 | s1) < 0) return TIME_NONE;
            second = s0 * 10 + s1;
        }
        return packTime(h0 * 10 + h1, m0 * 10 + m1, second);
    }

    private static int digit(char c) {
        return (c >= '0' && c <= '9') ? (c - '0') : -1;
    }

    /** Encodes seconds into a {@code payload[0]} word ({@code 0..=86399}, or {@link #TIME_PAYLOAD_NONE}). */
    public static int encodeTimePayload(int secs) {
        return isValidTime(secs) ? secs : TIME_PAYLOAD_NONE;
    }

    /** Decodes a {@code payload[0]} word into {@link #TIME_NONE}, valid seconds, or {@code null} if corrupt. */
    public static Integer decodeTimePayload(int word) {
        if (word == TIME_PAYLOAD_NONE) return TIME_NONE;
        final long u = Integer.toUnsignedLong(word);
        return u <= MAX_TIME_SECONDS ? (int) u : null;
    }

    /** Picks initial dialog time: clamped {@code value}, else clamped local clock or bounds. */
    public static int initialDialogTime(int value, int min, int max) {
        if (isValidTime(value)) {
            return clampTime(value, min, max);
        }
        final Calendar cal = Calendar.getInstance();
        final int now = packTime(cal.get(Calendar.HOUR_OF_DAY), cal.get(Calendar.MINUTE), 0);
        if (isValidTime(now)) {
            return clampTime(now, min, max);
        }
        final int[] bounds = normalizeBounds(min, max);
        if (bounds[0] != TIME_NONE) return bounds[0];
        if (bounds[1] != TIME_NONE) return bounds[1];
        return 0;
    }

    public static float defaultWidthDp() {
        return (float) NvTimePickerPolicy.TIME_PICKER_DEFAULT_WIDTH_PX;
    }

    public static float defaultHeightDp() {
        return (float) NvTimePickerPolicy.TIME_PICKER_DEFAULT_HEIGHT_PX;
    }

    public static float minWidthDp() {
        return (float) NvTimePickerPolicy.TIME_PICKER_MIN_WIDTH_PX;
    }

    public static float defaultCornerRadiusDp() {
        return (float) NvTimePickerPolicy.TIME_PICKER_CORNER_RADIUS_PX;
    }

    public static float defaultBorderWidthDp() {
        return (float) NvTimePickerPolicy.TIME_PICKER_BORDER_WIDTH_PX;
    }

    public static float defaultPaddingXDp() {
        return (float) NvTimePickerPolicy.TIME_PICKER_PADDING_X_PX;
    }

    public static float defaultIconSizeDp() {
        return (float) NvTimePickerPolicy.TIME_PICKER_ICON_SIZE_PX;
    }

    public static int surfaceRgba(boolean dark) {
        return (int) NvTimePickerPolicy.timePickerSurfaceRgba(dark ? 1 : 0);
    }

    public static int borderRgba(boolean dark) {
        return (int) NvTimePickerPolicy.timePickerBorderRgba(dark ? 1 : 0);
    }

    public static int borderRgba(boolean hasTint, int tintRgba, boolean dark) {
        return hasTint ? tintRgba : borderRgba(dark);
    }

    public static int textRgba(boolean dark) {
        return (int) NvTimePickerPolicy.timePickerTextRgba(dark ? 1 : 0);
    }

    public static int placeholderRgba(boolean dark) {
        return (int) NvTimePickerPolicy.timePickerPlaceholderRgba(dark ? 1 : 0);
    }

    public static int iconRgba(boolean dark) {
        return (int) NvTimePickerPolicy.timePickerIconRgba(dark ? 1 : 0);
    }

    public static int tintRgba(boolean dark) {
        return (int) NvTimePickerPolicy.timePickerTintRgba(dark ? 1 : 0);
    }

    /** Resolves intrinsic leaf content-box size for standalone {@code nv.time_picker}. */
    public static boolean measureLeaf(LeafMeasure.Input in, float[] outWh) {
        if (LeafMeasure.hasVisualChildren(in.flags)) return false;
        return LeafMeasure.clampedBox(in, defaultWidthDp(), defaultHeightDp(), minWidthDp(), outWh);
    }

    /** Decodes the {@code nv.time_picker} row for {@code nodeIndex}, or {@code null} if absent. */
    public static TimePickerModel decode(SceneReader scene, TableReader table, int nodeIndex) {
        if (scene == null || table == null || nodeIndex <= 0) return null;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return null;
        final int value = table.i32(row, NvTimePickerTables.TimePicker.VALUE);
        final int min = table.i32(row, NvTimePickerTables.TimePicker.MIN);
        final int max = table.i32(row, NvTimePickerTables.TimePicker.MAX);
        final int stepSeconds = table.u32(row, NvTimePickerTables.TimePicker.STEP_SECONDS);
        final boolean use24h = table.bool(row, NvTimePickerTables.TimePicker.USE_24H);
        final boolean disabled = table.bool(row, NvTimePickerTables.TimePicker.DISABLED);
        final String placeholder = scene.text(table, row, NvTimePickerTables.TimePicker.PLACEHOLDER);
        final String label = scene.text(table, row, NvTimePickerTables.TimePicker.LABEL);
        final boolean hasTint = table.isPresent(row, NvTimePickerTables.TimePicker.TINT);
        final int tintRgba = hasTint ? table.color(row, NvTimePickerTables.TimePicker.TINT) : 0;
        return new TimePickerModel(
                value,
                min,
                max,
                stepSeconds,
                use24h,
                disabled,
                placeholder != null ? placeholder : "",
                label != null ? label : "",
                hasTint,
                tintRgba);
    }

    public static boolean hasVisualChildren(SceneReader scene, int nodeIndex, TableReader layoutTable) {
        if (scene == null || nodeIndex <= 0) return false;
        final int count = scene.childCount(nodeIndex);
        for (int k = 0; k < count; k++) {
            final int childId = scene.childId(nodeIndex, k);
            final int childIdx = scene.resolve(childId);
            if (childIdx <= 0 || !scene.isLive(childIdx)) continue;
            if (isNonVisualChild(scene, childIdx, layoutTable)) continue;
            return true;
        }
        return false;
    }

    private static boolean isNonVisualChild(SceneReader scene, int childIdx, TableReader layoutTable) {
        if (scene.isInline(childIdx) || SceneSemantics.isHoisted(scene, childIdx)) return true;
        if (SceneSemantics.displayNone(scene, childIdx)) return true;
        if (layoutTable != null) {
            final int layoutRow = scene.rowOf(layoutTable, childIdx);
            if (layoutRow >= 0
                    && layoutTable.u32(layoutRow, NvTables.Layout.DISPLAY) == NvTables.Values.Display.NONE) {
                return true;
            }
        }
        return false;
    }

    public static boolean isExplicitZeroRadius(
            TableReader visual, int vr, boolean hasBg, boolean hasBorder, boolean hasOpacity) {
        if (visual == null || vr < 0) return false;
        final float r = SceneSemantics.finite(visual.f32(vr, NvTables.Visual.BORDER_RADIUS), 0f);
        if (r != 0f) return false;
        return !hasBg
                && visual.u32(vr, NvTables.Visual.BACKGROUND_FILL) == 0
                && !hasBorder
                && !hasOpacity
                && !visual.isPresent(vr, NvTables.Visual.Z_INDEX)
                && visual.u32(vr, NvTables.Visual.BOX_SHADOWS) == 0
                && SceneSemantics.finite(visual.f32(vr, NvTables.Visual.OUTLINE_WIDTH), 0f) <= 0f
                && visual.u32(vr, NvTables.Visual.VISIBILITY) == NvTables.Values.Visibility.INHERIT
                && visual.u32(vr, NvTables.Visual.OVERFLOW_X) == NvTables.Values.Overflow.VISIBLE
                && visual.u32(vr, NvTables.Visual.OVERFLOW_Y) == NvTables.Values.Overflow.VISIBLE
                && visual.u32(vr, NvTables.Visual.COLOR_SCHEME) == NvTables.Values.ColorSchemeHint.AUTO;
    }

    public int value() { return value; }
    public int min() { return min; }
    public int max() { return max; }
    public int stepSeconds() { return stepSeconds; }
    public boolean use24h() { return use24h; }
    public boolean disabled() { return disabled; }
    public String placeholder() { return placeholder; }
    public String label() { return label; }
    public boolean hasTint() { return hasTint; }
    public int tintRgba() { return tintRgba; }
}
