package io.github.nativeview.modules.date_picker;

import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.date_picker.generated.NvDatePickerPolicy;
import io.github.nativeview.modules.date_picker.generated.NvDatePickerTables;

import java.util.Calendar;
import java.util.Date;
import java.util.GregorianCalendar;
import java.util.TimeZone;

/**
 * Pure Java packed {@code YYYYMMDD} calendar math, UTC epoch conversions, row decoder, and
 * single-source {@link NvDatePickerPolicy} helpers for {@code nv.date_picker}, shared by Android
 * Views and Jetpack Compose.
 */
public final class DatePickerModel {
    public static final int DATE_NONE = 0;
    public static final int MIN_YEAR = 1;
    public static final int MAX_YEAR = 9999;
    public static final float DISABLED_OPACITY =
            NvDatePickerPolicy.DATE_PICKER_DISABLED_ALPHA_PCT / 100f;

    private static final TimeZone UTC = TimeZone.getTimeZone("UTC");

    private final int value;
    private final int min;
    private final int max;
    private final boolean disabled;
    private final String placeholder;
    private final String label;
    private final boolean hasTint;
    private final int tintRgba;

    private DatePickerModel(
            int value,
            int min,
            int max,
            boolean disabled,
            String placeholder,
            String label,
            boolean hasTint,
            int tintRgba) {
        this.value = value;
        this.min = min;
        this.max = max;
        this.disabled = disabled;
        this.placeholder = placeholder;
        this.label = label;
        this.hasTint = hasTint;
        this.tintRgba = tintRgba;
    }

    /** Returns {@code true} when Gregorian {@code year} is a leap year. */
    public static boolean isLeapYear(int year) {
        return (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    }

    /** Returns days in {@code (year, month)} ({@code 1..12}), or {@code 0} for invalid month. */
    public static int daysInMonth(int year, int month) {
        switch (month) {
            case 1:
            case 3:
            case 5:
            case 7:
            case 8:
            case 10:
            case 12:
                return 31;
            case 4:
            case 6:
            case 9:
            case 11:
                return 30;
            case 2:
                return isLeapYear(year) ? 29 : 28;
            default:
                return 0;
        }
    }

    /** Packs {@code (year, month, day)} into {@code YYYYMMDD}, or {@link #DATE_NONE} if invalid. */
    public static int packDate(int year, int month, int day) {
        if (year < MIN_YEAR || year > MAX_YEAR || month < 1 || month > 12) return DATE_NONE;
        final int dim = daysInMonth(year, month);
        if (day < 1 || day > dim) return DATE_NONE;
        return year * 10_000 + month * 100 + day;
    }

    /** Unpacks a valid {@code YYYYMMDD} integer into {@code [year, month, day]}, or {@code null}. */
    public static int[] unpackDate(int packed) {
        if (packed <= 0) return null;
        final int year = packed / 10_000;
        final int month = (packed / 100) % 100;
        final int day = packed % 100;
        if (packDate(year, month, day) != packed) return null;
        return new int[] {year, month, day};
    }

    /** Returns {@code true} when {@code packed} is a valid proleptic Gregorian {@code YYYYMMDD}. */
    public static boolean isValidDate(int packed) {
        return unpackDate(packed) != null;
    }

    /** Normalizes {@code (min, max)} into valid ordered bounds {@code [lo, hi]} ({@code 0} = unbounded). */
    public static int[] normalizeBounds(int min, int max) {
        final int lo = isValidDate(min) ? min : DATE_NONE;
        final int hi = isValidDate(max) ? max : DATE_NONE;
        if (lo != DATE_NONE && hi != DATE_NONE && lo > hi) {
            return new int[] {hi, lo};
        }
        return new int[] {lo, hi};
    }

    /** Clamps {@code val} to normalized {@code [min, max]}, or returns {@link #DATE_NONE} if invalid. */
    public static int clampDate(int val, int min, int max) {
        if (!isValidDate(val)) return DATE_NONE;
        final int[] bounds = normalizeBounds(min, max);
        int out = val;
        if (bounds[0] != DATE_NONE && out < bounds[0]) out = bounds[0];
        if (bounds[1] != DATE_NONE && out > bounds[1]) out = bounds[1];
        return out;
    }

    /** Formats a valid packed {@code YYYYMMDD} date as ISO-8601 {@code "YYYY-MM-DD"}, or {@code null}. */
    public static String formatIsoDate(int packed) {
        final int[] ymd = unpackDate(packed);
        if (ymd == null) return null;
        final int y = ymd[0];
        final int m = ymd[1];
        final int d = ymd[2];
        final char[] buf = new char[10];
        buf[0] = (char) ('0' + (y / 1000) % 10);
        buf[1] = (char) ('0' + (y / 100) % 10);
        buf[2] = (char) ('0' + (y / 10) % 10);
        buf[3] = (char) ('0' + y % 10);
        buf[4] = '-';
        buf[5] = (char) ('0' + m / 10);
        buf[6] = (char) ('0' + m % 10);
        buf[7] = '-';
        buf[8] = (char) ('0' + d / 10);
        buf[9] = (char) ('0' + d % 10);
        return new String(buf);
    }

    /** Parses a strict ISO-8601 {@code "YYYY-MM-DD"} string into {@code YYYYMMDD}, or {@link #DATE_NONE}. */
    public static int parseIsoDate(String s) {
        if (s == null || s.length() != 10 || s.charAt(4) != '-' || s.charAt(7) != '-') {
            return DATE_NONE;
        }
        final int y0 = digit(s.charAt(0));
        final int y1 = digit(s.charAt(1));
        final int y2 = digit(s.charAt(2));
        final int y3 = digit(s.charAt(3));
        final int m0 = digit(s.charAt(5));
        final int m1 = digit(s.charAt(6));
        final int d0 = digit(s.charAt(8));
        final int d1 = digit(s.charAt(9));
        if ((y0 | y1 | y2 | y3 | m0 | m1 | d0 | d1) < 0) return DATE_NONE;
        return packDate(y0 * 1000 + y1 * 100 + y2 * 10 + y3, m0 * 10 + m1, d0 * 10 + d1);
    }

    private static int digit(char c) {
        return (c >= '0' && c <= '9') ? (c - '0') : -1;
    }

    /**
     * Converts a valid packed {@code YYYYMMDD} date to UTC midnight epoch milliseconds using
     * {@link TimeZone#getTimeZone(String) TimeZone.getTimeZone("UTC")} so local timezone and DST
     * transitions never shift civil dates. Returns {@code Long.MIN_VALUE} when {@code packed} is invalid.
     */
    public static long toUtcEpochMillis(int packed) {
        final int[] ymd = unpackDate(packed);
        if (ymd == null) return Long.MIN_VALUE;
        final GregorianCalendar cal = new GregorianCalendar(UTC);
        cal.setGregorianChange(new Date(Long.MIN_VALUE));
        cal.clear();
        cal.set(ymd[0], ymd[1] - 1, ymd[2], 0, 0, 0);
        cal.set(Calendar.MILLISECOND, 0);
        return cal.getTimeInMillis();
    }

    /**
     * Converts UTC epoch milliseconds back to a packed {@code YYYYMMDD} civil date using
     * {@link TimeZone#getTimeZone(String) TimeZone.getTimeZone("UTC")}.
     */
    public static int fromUtcEpochMillis(long epochMillis) {
        final GregorianCalendar cal = new GregorianCalendar(UTC);
        cal.setGregorianChange(new Date(Long.MIN_VALUE));
        cal.setTimeInMillis(epochMillis);
        if (cal.get(Calendar.ERA) != GregorianCalendar.AD) return DATE_NONE;
        return packDate(
                cal.get(Calendar.YEAR),
                cal.get(Calendar.MONTH) + 1,
                cal.get(Calendar.DAY_OF_MONTH));
    }

    /** Returns today's UTC civil date packed as {@code YYYYMMDD}. */
    public static int todayUtcPacked() {
        return fromUtcEpochMillis(System.currentTimeMillis());
    }

    /**
     * Converts a valid packed {@code YYYYMMDD} date to local-timezone start-of-day
     * ({@code 00:00:00.000}) epoch milliseconds exclusively for Android's local-calendar
     * {@link android.widget.DatePicker#setMinDate(long)}. Returns {@code Long.MIN_VALUE} if invalid.
     */
    public static long toLocalStartOfDayMillis(int packed) {
        final int[] ymd = unpackDate(packed);
        if (ymd == null) return Long.MIN_VALUE;
        final Calendar cal = Calendar.getInstance();
        if (cal instanceof GregorianCalendar) {
            ((GregorianCalendar) cal).setGregorianChange(new Date(Long.MIN_VALUE));
        }
        cal.clear();
        cal.set(ymd[0], ymd[1] - 1, ymd[2], 0, 0, 0);
        cal.set(Calendar.MILLISECOND, 0);
        return cal.getTimeInMillis();
    }

    /**
     * Converts a valid packed {@code YYYYMMDD} date to local-timezone end-of-day
     * ({@code 23:59:59.999}) epoch milliseconds exclusively for Android's local-calendar
     * {@link android.widget.DatePicker#setMaxDate(long)}. Returns {@code Long.MIN_VALUE} if invalid.
     */
    public static long toLocalEndOfDayMillis(int packed) {
        final int[] ymd = unpackDate(packed);
        if (ymd == null) return Long.MIN_VALUE;
        final Calendar cal = Calendar.getInstance();
        if (cal instanceof GregorianCalendar) {
            ((GregorianCalendar) cal).setGregorianChange(new Date(Long.MIN_VALUE));
        }
        cal.clear();
        cal.set(ymd[0], ymd[1] - 1, ymd[2], 23, 59, 59);
        cal.set(Calendar.MILLISECOND, 999);
        return cal.getTimeInMillis();
    }

    /** Returns today's local-timezone civil date packed as {@code YYYYMMDD}. */
    public static int todayLocalPacked() {
        final Calendar cal = Calendar.getInstance();
        if (cal instanceof GregorianCalendar) {
            ((GregorianCalendar) cal).setGregorianChange(new Date(Long.MIN_VALUE));
        }
        return packDate(
                cal.get(Calendar.YEAR),
                cal.get(Calendar.MONTH) + 1,
                cal.get(Calendar.DAY_OF_MONTH));
    }

    /** Picks the initial date for Android's local-calendar dialog: valid value, else clamped local today/bounds. */
    public static int initialLocalDialogDate(int value, int min, int max) {
        if (isValidDate(value)) {
            return clampDate(value, min, max);
        }
        final int today = todayLocalPacked();
        if (isValidDate(today)) {
            return clampDate(today, min, max);
        }
        final int[] bounds = normalizeBounds(min, max);
        if (bounds[0] != DATE_NONE) return bounds[0];
        if (bounds[1] != DATE_NONE) return bounds[1];
        return 20260101;
    }

    /** Picks the initial date to highlight in a picker dialog: valid value, else clamped today/min. */
    public static int initialDialogDate(int value, int min, int max) {
        if (isValidDate(value)) {
            return clampDate(value, min, max);
        }
        final int today = todayUtcPacked();
        if (isValidDate(today)) {
            return clampDate(today, min, max);
        }
        final int[] bounds = normalizeBounds(min, max);
        if (bounds[0] != DATE_NONE) return bounds[0];
        if (bounds[1] != DATE_NONE) return bounds[1];
        return 20260101;
    }

    /** Encodes a packed date into a {@code payload[0]} word ({@code 0} if unset/invalid). */
    public static int encodeDatePayload(int packed) {
        return isValidDate(packed) ? packed : DATE_NONE;
    }

    /** Decodes a {@code payload[0]} word into {@code 0} (cleared), valid {@code YYYYMMDD}, or {@code -1}. */
    public static int decodeDatePayload(int word) {
        if (word == 0) return DATE_NONE;
        return isValidDate(word) ? word : -1;
    }

    /** Default trigger width in logical dp from generated {@link NvDatePickerPolicy}. */
    public static float defaultWidthDp() {
        return (float) NvDatePickerPolicy.DATE_PICKER_DEFAULT_WIDTH_PX;
    }

    /** Default trigger height in logical dp from generated {@link NvDatePickerPolicy}. */
    public static float defaultHeightDp() {
        return (float) NvDatePickerPolicy.DATE_PICKER_DEFAULT_HEIGHT_PX;
    }

    /** Minimum trigger width in logical dp from generated {@link NvDatePickerPolicy}. */
    public static float minWidthDp() {
        return (float) NvDatePickerPolicy.DATE_PICKER_MIN_WIDTH_PX;
    }

    /** Default corner radius in logical dp from generated {@link NvDatePickerPolicy}. */
    public static float defaultCornerRadiusDp() {
        return (float) NvDatePickerPolicy.DATE_PICKER_CORNER_RADIUS_PX;
    }

    /** Default horizontal content padding in logical dp from generated {@link NvDatePickerPolicy}. */
    public static float defaultPaddingXDp() {
        return (float) NvDatePickerPolicy.DATE_PICKER_PADDING_X_PX;
    }

    /** Default trailing calendar icon size in logical dp from generated {@link NvDatePickerPolicy}. */
    public static float defaultIconSizeDp() {
        return (float) NvDatePickerPolicy.DATE_PICKER_ICON_SIZE_PX;
    }

    /** Default trigger background RGBA word from generated {@link NvDatePickerPolicy}. */
    public static int defaultBgRgba() {
        return (int) NvDatePickerPolicy.DATE_PICKER_BG_RGBA;
    }

    /** Scheme-aware default trigger background RGBA word from generated {@link NvDatePickerPolicy}. */
    public static int defaultBgRgba(boolean dark) {
        return (int) (dark ? NvDatePickerPolicy.DATE_PICKER_DARK_BG_RGBA : NvDatePickerPolicy.DATE_PICKER_BG_RGBA);
    }

    /** Default trigger border stroke RGBA word from generated {@link NvDatePickerPolicy}. */
    public static int defaultBorderRgba() {
        return (int) NvDatePickerPolicy.DATE_PICKER_BORDER_RGBA;
    }

    /** Scheme-aware default trigger border stroke RGBA word from generated {@link NvDatePickerPolicy}. */
    public static int defaultBorderRgba(boolean dark) {
        return (int) (dark ? NvDatePickerPolicy.DATE_PICKER_DARK_BORDER_RGBA : NvDatePickerPolicy.DATE_PICKER_BORDER_RGBA);
    }

    /** Default date text RGBA word from generated {@link NvDatePickerPolicy}. */
    public static int defaultTextRgba() {
        return (int) NvDatePickerPolicy.DATE_PICKER_TEXT_RGBA;
    }

    /** Scheme-aware default date text RGBA word from generated {@link NvDatePickerPolicy}. */
    public static int defaultTextRgba(boolean dark) {
        return (int) (dark ? NvDatePickerPolicy.DATE_PICKER_DARK_TEXT_RGBA : NvDatePickerPolicy.DATE_PICKER_TEXT_RGBA);
    }

    /** Default placeholder text RGBA word from generated {@link NvDatePickerPolicy}. */
    public static int defaultPlaceholderRgba() {
        return (int) NvDatePickerPolicy.DATE_PICKER_PLACEHOLDER_RGBA;
    }

    /** Scheme-aware default placeholder text RGBA word from generated {@link NvDatePickerPolicy}. */
    public static int defaultPlaceholderRgba(boolean dark) {
        return (int) (dark ? NvDatePickerPolicy.DATE_PICKER_DARK_PLACEHOLDER_RGBA : NvDatePickerPolicy.DATE_PICKER_PLACEHOLDER_RGBA);
    }

    /** Default accent tint RGBA word from generated {@link NvDatePickerPolicy}. */
    public static int defaultTintRgba() {
        return (int) NvDatePickerPolicy.DATE_PICKER_TINT_RGBA;
    }

    /** Resolved border RGBA word preferring explicit {@code tint} over {@link NvDatePickerPolicy}. */
    public static int borderRgba(boolean hasTint, int tintRgba) {
        return hasTint ? tintRgba : defaultBorderRgba();
    }

    /** Scheme-aware border RGBA word preferring explicit {@code tint} over {@link NvDatePickerPolicy}. */
    public static int borderRgba(boolean hasTint, int tintRgba, boolean dark) {
        return hasTint ? tintRgba : defaultBorderRgba(dark);
    }

    /** Resolves intrinsic leaf content-box size for standalone {@code nv.date_picker}. */
    public static boolean measureLeaf(LeafMeasure.Input in, float[] outWh) {
        return LeafMeasure.clampedBox(in, defaultWidthDp(), defaultHeightDp(), minWidthDp(), outWh);
    }

    /** Decodes the {@code nv.date_picker} row for {@code nodeIndex}, or {@code null} if absent. */
    public static DatePickerModel decode(SceneReader scene, TableReader table, int nodeIndex) {
        if (scene == null || table == null || nodeIndex <= 0) return null;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return null;
        final int value = table.i32(row, NvDatePickerTables.DatePicker.VALUE);
        final int min = table.i32(row, NvDatePickerTables.DatePicker.MIN);
        final int max = table.i32(row, NvDatePickerTables.DatePicker.MAX);
        final boolean disabled = table.bool(row, NvDatePickerTables.DatePicker.DISABLED);
        final String placeholder = scene.text(table, row, NvDatePickerTables.DatePicker.PLACEHOLDER);
        final String label = scene.text(table, row, NvDatePickerTables.DatePicker.LABEL);
        final boolean hasTint = table.isPresent(row, NvDatePickerTables.DatePicker.TINT);
        final int tintRgba = hasTint ? table.color(row, NvDatePickerTables.DatePicker.TINT) : 0;
        return new DatePickerModel(
                value,
                min,
                max,
                disabled,
                placeholder != null ? placeholder : "",
                label != null ? label : "",
                hasTint,
                tintRgba);
    }

    /**
     * Returns {@code true} when {@code nodeIndex} owns at least one visual child that should defer
     * standalone date picker rendering, skipping inline, hoisted, and {@code display:none} children.
     */
    public static boolean hasVisualChildren(
            SceneReader scene, int nodeIndex, TableReader layoutTable) {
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

    private static boolean isNonVisualChild(
            SceneReader scene, int childIdx, TableReader layoutTable) {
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

    /** Detects an explicit {@code Visual.border_radius == 0} override without other visual chrome. */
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
                && visual.u32(vr, NvTables.Visual.OVERFLOW_Y) == NvTables.Values.Overflow.VISIBLE;
    }

    public int value() {
        return value;
    }

    public int min() {
        return min;
    }

    public int max() {
        return max;
    }

    public boolean disabled() {
        return disabled;
    }

    public String placeholder() {
        return placeholder;
    }

    public String label() {
        return label;
    }

    public boolean hasTint() {
        return hasTint;
    }

    public int tintRgba() {
        return tintRgba;
    }
}
