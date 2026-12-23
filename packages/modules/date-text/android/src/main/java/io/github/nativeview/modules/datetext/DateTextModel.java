package io.github.nativeview.modules.datetext;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.datetext.generated.NvDateTextTables;
import java.math.BigInteger;
import java.util.Objects;

/**
 * Pure-JVM decoded model for an {@code nv.date_text} table row.
 *
 * <p>Provides:
 * <ul>
 *   <li>Overflow-clamped wall-clock epoch to {@code SystemClock.elapsedRealtime()} base conversion
 *       ({@link #epochToElapsedRealtime(long, long, long)}) for Android {@code Chronometer}.
 *   <li>Deterministic fallback formatting ({@link #formatAt(long)}) matching
 *       {@code nativeview_date_text::DateText::format_into} across all 6 modes and {@code Long.MIN_VALUE}..
 *       {@code Long.MAX_VALUE}.
 *   <li>Pure-JVM presentation lowering ({@link #resolvePresentation(long, long)}).
 * </ul>
 */
public final class DateTextModel {

    /** Maximum span (100 years) eligible for live ticking {@code Chronometer} presentation. */
    public static final long MAX_LIVE_CHRONOMETER_SPAN_S = 100L * 365L * 86_400L;

    private static final BigInteger BIG_THOUSAND = BigInteger.valueOf(1000L);
    private static final BigInteger BIG_MAX_CHRONOMETER_SPAN_MS =
            BigInteger.valueOf(MAX_LIVE_CHRONOMETER_SPAN_S).multiply(BIG_THOUSAND);
    private static final BigInteger BIG_LONG_MIN = BigInteger.valueOf(Long.MIN_VALUE);
    private static final BigInteger BIG_LONG_MAX = BigInteger.valueOf(Long.MAX_VALUE);

    /** Formatting mode matching {@code nativeview_date_text::DateTextMode}. */
    public enum Mode {
        TIMER(NvDateTextTables.Values.DateTextMode.TIMER),
        BOUNDED_COUNTDOWN(NvDateTextTables.Values.DateTextMode.BOUNDED_COUNTDOWN),
        RELATIVE(NvDateTextTables.Values.DateTextMode.RELATIVE),
        TIME(NvDateTextTables.Values.DateTextMode.TIME),
        DATE(NvDateTextTables.Values.DateTextMode.DATE),
        OFFSET(NvDateTextTables.Values.DateTextMode.OFFSET);

        public final int wireValue;

        Mode(int wireValue) {
            this.wireValue = wireValue;
        }

        public static Mode fromWire(int raw) {
            switch (raw) {
                case NvDateTextTables.Values.DateTextMode.BOUNDED_COUNTDOWN:
                    return BOUNDED_COUNTDOWN;
                case NvDateTextTables.Values.DateTextMode.RELATIVE:
                    return RELATIVE;
                case NvDateTextTables.Values.DateTextMode.TIME:
                    return TIME;
                case NvDateTextTables.Values.DateTextMode.DATE:
                    return DATE;
                case NvDateTextTables.Values.DateTextMode.OFFSET:
                    return OFFSET;
                case NvDateTextTables.Values.DateTextMode.TIMER:
                default:
                    return TIMER;
            }
        }
    }

    /** Resolved Android widget presentation strategy. */
    public static final class Presentation {
        public enum Kind {
            CHRONOMETER,
            STATIC_TEXT
        }

        private final Kind kind;
        private final long baseElapsedMs;
        private final boolean countDown;
        private final boolean started;
        private final String text;

        private Presentation(Kind kind, long baseElapsedMs, boolean countDown, boolean started, String text) {
            this.kind = kind;
            this.baseElapsedMs = baseElapsedMs;
            this.countDown = countDown;
            this.started = started;
            this.text = text;
        }

        public static Presentation chronometer(long baseElapsedMs, boolean countDown, boolean started) {
            return new Presentation(Kind.CHRONOMETER, baseElapsedMs, countDown, started, "");
        }

        public static Presentation staticText(String text) {
            return new Presentation(Kind.STATIC_TEXT, 0L, false, false, text == null ? "" : text);
        }

        public Kind kind() {
            return kind;
        }

        public boolean isChronometer() {
            return kind == Kind.CHRONOMETER;
        }

        public long baseElapsedMs() {
            return baseElapsedMs;
        }

        public boolean countDown() {
            return countDown;
        }

        public boolean started() {
            return started;
        }

        public String text() {
            return text;
        }
    }

    private final long startEpochS;
    private final long targetEpochS;
    private final Mode mode;
    private final String fallback;

    public DateTextModel(long startEpochS, long targetEpochS, Mode mode, String fallback) {
        this.startEpochS = startEpochS;
        this.targetEpochS = targetEpochS;
        this.mode = Objects.requireNonNull(mode, "mode");
        this.fallback = fallback == null ? "" : fallback;
    }

    /** Creates a model from Unix epoch milliseconds (floor-divided to whole seconds). */
    public static DateTextModel fromEpochMs(long startEpochMs, long targetEpochMs, Mode mode, String fallback) {
        return new DateTextModel(
                Math.floorDiv(startEpochMs, 1000L),
                Math.floorDiv(targetEpochMs, 1000L),
                mode,
                fallback);
    }

    /** Creates a model from a generated {@link NvDateTextTables.DateText.Row} and resolved fallback text. */
    public static DateTextModel fromRow(NvDateTextTables.DateText.Row row, String fallback) {
        Objects.requireNonNull(row, "row");
        return new DateTextModel(row.startEpochS, row.targetEpochS, Mode.fromWire(row.mode), fallback);
    }

    public long startEpochS() {
        return startEpochS;
    }

    public long targetEpochS() {
        return targetEpochS;
    }

    public Mode mode() {
        return mode;
    }

    public String fallback() {
        return fallback;
    }

    /** True when formatting depends on the live wall clock (matches {@code nativeview_date_text::DateTextRef::is_time_varying}). */
    public static boolean isTimeVarying(long startEpochS, long targetEpochS, Mode mode, String fallback) {
        if (mode == null) return false;
        switch (mode) {
            case TIMER:
            case BOUNDED_COUNTDOWN:
                return targetEpochS != 0L || startEpochS != 0L;
            case RELATIVE:
            case OFFSET:
                return targetEpochS != 0L || fallback == null || fallback.isEmpty();
            case TIME:
            case DATE:
            default:
                return false;
        }
    }

    public boolean isTimeVarying() {
        return isTimeVarying(startEpochS, targetEpochS, mode, fallback);
    }

    /**
     * Converts a wall-clock Unix epoch second into Android's {@code SystemClock.elapsedRealtime()}
     * domain: {@code nowElapsedMs + (targetEpochS * 1000 - nowWallMs)}, clamping cleanly to
     * {@code [Long.MIN_VALUE, Long.MAX_VALUE]} without 64-bit wraparound.
     */
    public static long epochToElapsedRealtime(long targetEpochS, long nowWallMs, long nowElapsedMs) {
        final BigInteger targetMs = BigInteger.valueOf(targetEpochS).multiply(BIG_THOUSAND);
        final BigInteger deltaMs = targetMs.subtract(BigInteger.valueOf(nowWallMs));
        final BigInteger base = BigInteger.valueOf(nowElapsedMs).add(deltaMs);
        if (base.compareTo(BIG_LONG_MAX) > 0) return Long.MAX_VALUE;
        if (base.compareTo(BIG_LONG_MIN) < 0) return Long.MIN_VALUE;
        return base.longValue();
    }

    /** Resolves whether this row lowers to a live {@code Chronometer} or a static {@code TextView}. */
    public Presentation resolvePresentation(long nowWallMs, long nowElapsedMs) {
        final long nowEpochS = Math.floorDiv(nowWallMs, 1000L);
        final String timerFallback = fallback.isEmpty() ? "0:00" : fallback;
        switch (mode) {
            case BOUNDED_COUNTDOWN: {
                if (startEpochS == 0L && targetEpochS == 0L) {
                    return Presentation.staticText(timerFallback);
                }
                if ((startEpochS != 0L && (nowEpochS < startEpochS || targetEpochS <= startEpochS))
                        || nowEpochS >= targetEpochS) {
                    return Presentation.staticText(formatAt(nowEpochS));
                }
                return chronometerOrStatic(targetEpochS, nowWallMs, nowElapsedMs, true, nowEpochS);
            }
            case TIMER: {
                if (startEpochS == 0L && targetEpochS == 0L) {
                    return Presentation.staticText(timerFallback);
                }
                if (targetEpochS != 0L) {
                    return chronometerOrStatic(
                            targetEpochS, nowWallMs, nowElapsedMs, targetEpochS > nowEpochS, nowEpochS);
                }
                if (nowEpochS < startEpochS) {
                    return Presentation.staticText("0:00");
                }
                return chronometerOrStatic(startEpochS, nowWallMs, nowElapsedMs, false, nowEpochS);
            }
            case RELATIVE:
            case OFFSET:
            case TIME:
            case DATE:
            default:
                return Presentation.staticText(formatAt(nowEpochS));
        }
    }

    /** Deterministic formatter matching {@code nativeview_date_text::DateText::format_into} bit-for-bit. */
    public String formatAt(long nowEpochS) {
        final StringBuilder out = new StringBuilder(32);
        formatInto(startEpochS, targetEpochS, mode, fallback, nowEpochS, out);
        return out.toString();
    }

    /** Formats a {@code nv.date_text} specification into {@code out} matching Rust {@code nativeview-date-text} with zero heap allocations. */
    public static void formatInto(
            long startEpochS,
            long targetEpochS,
            Mode mode,
            String fallback,
            long nowEpochS,
            StringBuilder out) {
        final String fb = fallback == null ? "" : fallback;
        switch (mode) {
            case TIMER:
                if (targetEpochS != 0L) {
                    writeHmsUnsigned(absDiffUnsigned(targetEpochS, nowEpochS), out);
                } else if (startEpochS != 0L) {
                    writeHmsUnsigned(positiveDiffUnsigned(nowEpochS, startEpochS), out);
                } else {
                    out.append(fb.isEmpty() ? "0:00" : fb);
                }
                break;
            case BOUNDED_COUNTDOWN:
                if (targetEpochS == 0L && startEpochS == 0L) {
                    out.append(fb.isEmpty() ? "0:00" : fb);
                    return;
                }
                final long effectiveNow = (startEpochS != 0L && nowEpochS < startEpochS) ? startEpochS : nowEpochS;
                writeHmsUnsigned(positiveDiffUnsigned(targetEpochS, effectiveNow), out);
                break;
            case RELATIVE:
                if (targetEpochS == 0L && !fb.isEmpty()) {
                    out.append(fb);
                    return;
                }
                writeCompactDurationUnsigned(absDiffUnsigned(targetEpochS, nowEpochS), out);
                break;
            case OFFSET:
                if (targetEpochS == 0L && !fb.isEmpty()) {
                    out.append(fb);
                    return;
                }
                if (targetEpochS == nowEpochS) {
                    out.append("now");
                } else {
                    out.append(targetEpochS > nowEpochS ? '+' : '-');
                    writeCompactDurationUnsigned(absDiffUnsigned(targetEpochS, nowEpochS), out);
                }
                break;
            case TIME:
                if (targetEpochS == 0L && !fb.isEmpty()) {
                    out.append(fb);
                    return;
                }
                final int secsOfDay = (int) Math.floorMod(targetEpochS, 86_400L);
                appendTwoDigits(secsOfDay / 3_600, out);
                out.append(':');
                appendTwoDigits((secsOfDay % 3_600) / 60, out);
                break;
            case DATE:
                if (targetEpochS == 0L && !fb.isEmpty()) {
                    out.append(fb);
                    return;
                }
                writeUtcDate(targetEpochS, out);
                break;
        }
    }

    private static void writeUtcDate(long epochS, StringBuilder out) {
        final long days = Math.floorDiv(epochS, 86_400L);
        final long z = days + 719_468L;
        final long era = Math.floorDiv(z, 146_097L);
        final long doe = z - era * 146_097L;
        final long yoe = (doe - doe / 1_460L + doe / 36_524L - doe / 146_096L) / 365L;
        final long y = yoe + era * 400L;
        final long doy = doe - (365L * yoe + yoe / 4L - yoe / 100L);
        final long mp = (5L * doy + 2L) / 153L;
        final int day = (int) (doy - (153L * mp + 2L) / 5L + 1L);
        final int month = (int) (mp < 10L ? mp + 3L : mp - 9L);
        final long year = y + (month <= 2 ? 1L : 0L);
        appendYear(year, out);
        out.append('-');
        appendTwoDigits(month, out);
        out.append('-');
        appendTwoDigits(day, out);
    }

    /**
     * Converts Unix {@code epochS} into UTC {@code {year, month, day, hour, minute, second}} using
     * Howard Hinnant's exact civil-from-days algorithm (matches {@code nativeview_date_text::utc_components}).
     */
    public static long[] utcComponents(long epochS) {
        final long days = Math.floorDiv(epochS, 86_400L);
        final int secsOfDay = (int) Math.floorMod(epochS, 86_400L);
        final int hour = secsOfDay / 3_600;
        final int minute = (secsOfDay % 3_600) / 60;
        final int second = secsOfDay % 60;

        final long z = days + 719_468L;
        final long era = Math.floorDiv(z, 146_097L);
        final long doe = z - era * 146_097L;
        final long yoe = (doe - doe / 1_460L + doe / 36_524L - doe / 146_096L) / 365L;
        final long y = yoe + era * 400L;
        final long doy = doe - (365L * yoe + yoe / 4L - yoe / 100L);
        final long mp = (5L * doy + 2L) / 153L;
        final int day = (int) (doy - (153L * mp + 2L) / 5L + 1L);
        final int month = (int) (mp < 10L ? mp + 3L : mp - 9L);
        final long year = y + (month <= 2 ? 1L : 0L);
        return new long[] {year, month, day, hour, minute, second};
    }

    /** Decodes the {@code nv.date_text} row attached to {@code node} in {@code reader}. */
    public static DateTextModel decode(SceneReader reader, int node) {
        if (reader == null) return null;
        return decode(reader, reader.findTable(NvDateTextTables.DateText.KEY), node);
    }

    /** Decodes the {@code nv.date_text} row of {@code node} using an already-resolved {@link TableReader}. */
    public static DateTextModel decode(SceneReader reader, TableReader table, int node) {
        if (reader == null
                || table == null
                || !NvDateTextTables.DateText.KEY.equals(table.key())
                || table.words() < NvDateTextTables.DateText.WORDS) {
            return null;
        }
        final int row = reader.rowOf(table, node);
        if (row < 0) return null;
        final NvDateTextTables.DateText.Row decoded = NvDateTextTables.DateText.Row.decode(table, row);
        final String fallback = decoded.fallbackLen > 0
                ? reader.text(table, row, NvDateTextTables.DateText.FALLBACK)
                : "";
        return fromRow(decoded, fallback);
    }

    private Presentation chronometerOrStatic(
            long anchorEpochS, long nowWallMs, long nowElapsedMs, boolean countDown, long nowEpochS) {
        final BigInteger targetMs = BigInteger.valueOf(anchorEpochS).multiply(BIG_THOUSAND);
        final BigInteger deltaMs = targetMs.subtract(BigInteger.valueOf(nowWallMs));
        if (deltaMs.abs().compareTo(BIG_MAX_CHRONOMETER_SPAN_MS) > 0) {
            return Presentation.staticText(formatAt(nowEpochS));
        }
        final BigInteger base = BigInteger.valueOf(nowElapsedMs).add(deltaMs);
        if (base.compareTo(BIG_LONG_MAX) > 0 || base.compareTo(BIG_LONG_MIN) < 0) {
            return Presentation.staticText(formatAt(nowEpochS));
        }
        return Presentation.chronometer(base.longValue(), countDown, true);
    }

    private static long absDiffUnsigned(long a, long b) {
        final long ua = a ^ Long.MIN_VALUE;
        final long ub = b ^ Long.MIN_VALUE;
        return a >= b ? (ua - ub) : (ub - ua);
    }

    private static long positiveDiffUnsigned(long a, long b) {
        return a <= b ? 0L : (a ^ Long.MIN_VALUE) - (b ^ Long.MIN_VALUE);
    }

    private static void writeHmsUnsigned(long totalSecsU, StringBuilder out) {
        final long hours = Long.divideUnsigned(totalSecsU, 3_600L);
        final int rem = (int) Long.remainderUnsigned(totalSecsU, 3_600L);
        final int mins = rem / 60;
        final int secs = rem % 60;
        if (hours > 0L) {
            out.append(hours);
            out.append(':');
            appendTwoDigits(mins, out);
            out.append(':');
            appendTwoDigits(secs, out);
        } else {
            out.append(mins);
            out.append(':');
            appendTwoDigits(secs, out);
        }
    }

    private static void writeCompactDurationUnsigned(long totalSecsU, StringBuilder out) {
        if (totalSecsU == 0L) {
            out.append("0s");
        } else if (Long.compareUnsigned(totalSecsU, 60L) < 0) {
            out.append((int) totalSecsU).append('s');
        } else if (Long.compareUnsigned(totalSecsU, 3_600L) < 0) {
            final int total = (int) totalSecsU;
            final int mins = total / 60;
            final int secs = total % 60;
            out.append(mins).append('m');
            if (secs > 0) out.append(' ').append(secs).append('s');
        } else if (Long.compareUnsigned(totalSecsU, 86_400L) < 0) {
            final int total = (int) totalSecsU;
            final int hours = total / 3_600;
            final int mins = (total % 3_600) / 60;
            out.append(hours).append('h');
            if (mins > 0) out.append(' ').append(mins).append('m');
        } else {
            final long days = Long.divideUnsigned(totalSecsU, 86_400L);
            final int hours = (int) Long.remainderUnsigned(totalSecsU, 86_400L) / 3_600;
            out.append(days).append('d');
            if (hours > 0) out.append(' ').append(hours).append('h');
        }
    }

    private static void appendTwoDigits(int v, StringBuilder out) {
        if (v < 10) out.append('0');
        out.append(v);
    }

    private static void appendYear(long year, StringBuilder out) {
        final long abs;
        if (year < 0) {
            out.append('-');
            abs = -year;
        } else {
            abs = year;
        }
        if (abs < 10) out.append("000");
        else if (abs < 100) out.append("00");
        else if (abs < 1000) out.append('0');
        out.append(abs);
    }
}
