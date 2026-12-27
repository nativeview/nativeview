package io.github.nativeview.modules.datetext;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.datetext.generated.NvDateTextTables;
import java.math.BigInteger;
import java.util.Objects;

/**
 * Pure-JVM decoded model for an {@code nv.date_text} table row.
 *
 * <p>Delegates calendar, timezone, natural relative, and tooltip formatting to
 * {@link DateTextFormatter} for exact parity with {@code nativeview-date-text}.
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

    /** Relative presentation style matching {@code nativeview_date_text::RelativeTimestampStyle}. */
    public enum RelativeStyle {
        COMPACT(NvDateTextTables.Values.RelativeTimestampStyle.COMPACT),
        NATURAL(NvDateTextTables.Values.RelativeTimestampStyle.NATURAL);

        public final int wireValue;

        RelativeStyle(int wireValue) {
            this.wireValue = wireValue;
        }

        public static RelativeStyle fromWire(int raw) {
            return raw == NvDateTextTables.Values.RelativeTimestampStyle.NATURAL ? NATURAL : COMPACT;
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

        public Kind kind() { return kind; }
        public boolean isChronometer() { return kind == Kind.CHRONOMETER; }
        public long baseElapsedMs() { return baseElapsedMs; }
        public boolean countDown() { return countDown; }
        public boolean started() { return started; }
        public String text() { return text; }
    }

    private final long startEpochS;
    private final long targetEpochS;
    private final Mode mode;
    private final RelativeStyle relativeStyle;
    private final String fallback;
    private final String timeZone;
    private final String locale;

    public DateTextModel(long startEpochS, long targetEpochS, Mode mode, String fallback) {
        this(startEpochS, targetEpochS, mode, RelativeStyle.COMPACT, fallback, "", "");
    }

    public DateTextModel(
            long startEpochS,
            long targetEpochS,
            Mode mode,
            RelativeStyle relativeStyle,
            String fallback,
            String timeZone,
            String locale) {
        this.startEpochS = startEpochS;
        this.targetEpochS = targetEpochS;
        this.mode = Objects.requireNonNull(mode, "mode");
        this.relativeStyle = relativeStyle == null ? RelativeStyle.COMPACT : relativeStyle;
        this.fallback = fallback == null ? "" : fallback;
        this.timeZone = timeZone == null ? "" : timeZone;
        this.locale = locale == null ? "" : locale;
    }

    /** Creates a model from Unix epoch milliseconds (floor-divided to whole seconds). */
    public static DateTextModel fromEpochMs(long startEpochMs, long targetEpochMs, Mode mode, String fallback) {
        return new DateTextModel(
                Math.floorDiv(startEpochMs, 1000L), Math.floorDiv(targetEpochMs, 1000L), mode, fallback);
    }

    /** Creates a model from a generated {@link NvDateTextTables.DateText.Row} and resolved fallback text. */
    public static DateTextModel fromRow(NvDateTextTables.DateText.Row row, String fallback) {
        return fromRow(row, fallback, "", "");
    }

    /** Creates a model from a generated {@link NvDateTextTables.DateText.Row} and resolved strings. */
    public static DateTextModel fromRow(
            NvDateTextTables.DateText.Row row, String fallback, String timeZone, String locale) {
        Objects.requireNonNull(row, "row");
        return new DateTextModel(
                row.startEpochS,
                row.targetEpochS,
                Mode.fromWire(row.mode),
                RelativeStyle.fromWire(row.relativeStyle),
                fallback,
                timeZone,
                locale);
    }

    public long startEpochS() { return startEpochS; }
    public long targetEpochS() { return targetEpochS; }
    public Mode mode() { return mode; }
    public RelativeStyle relativeStyle() { return relativeStyle; }
    public String fallback() { return fallback; }
    public String timeZone() { return timeZone; }
    public String locale() { return locale; }

    /** True when formatting depends on the live wall clock. */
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

    /** Converts a wall-clock Unix epoch second into Android's {@code elapsedRealtime()} domain safely. */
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
            case BOUNDED_COUNTDOWN:
                if (startEpochS == 0L && targetEpochS == 0L) return Presentation.staticText(timerFallback);
                if ((startEpochS != 0L && (nowEpochS < startEpochS || targetEpochS <= startEpochS))
                        || nowEpochS >= targetEpochS) {
                    return Presentation.staticText(formatAt(nowEpochS));
                }
                return chronometerOrStatic(targetEpochS, nowWallMs, nowElapsedMs, true, nowEpochS);
            case TIMER:
                if (startEpochS == 0L && targetEpochS == 0L) return Presentation.staticText(timerFallback);
                if (targetEpochS != 0L) {
                    return chronometerOrStatic(
                            targetEpochS, nowWallMs, nowElapsedMs, targetEpochS > nowEpochS, nowEpochS);
                }
                if (nowEpochS < startEpochS) return Presentation.staticText("0:00");
                return chronometerOrStatic(startEpochS, nowWallMs, nowElapsedMs, false, nowEpochS);
            default:
                return Presentation.staticText(formatAt(nowEpochS));
        }
    }

    /** Deterministic formatter matching {@code nativeview_date_text::DateText::format_into_with_options}. */
    public String formatAt(long nowEpochS) {
        final StringBuilder out = new StringBuilder(48);
        formatInto(startEpochS, targetEpochS, mode, relativeStyle, timeZone, locale, fallback, nowEpochS, out);
        return out.toString();
    }

    /** Formats a localized exact local + UTC hover tooltip for this row's primary anchor epoch. */
    public String formatTooltip() {
        final long anchor = targetEpochS != 0L ? targetEpochS : startEpochS;
        return anchor == 0L ? "" : DateTextFormatter.formatTooltip(anchor, timeZone, locale);
    }

    /** Formats a localized exact local + UTC hover tooltip for {@code epochS}. */
    public static String formatTooltip(long epochS, String timeZone, String locale) {
        return DateTextFormatter.formatTooltip(epochS, timeZone, locale);
    }

    /** Formats an exact local + UTC hover tooltip for {@code epochS} in English. */
    public static String formatTooltip(long epochS, String timeZone) {
        return DateTextFormatter.formatTooltip(epochS, timeZone, "");
    }

    /** Adaptive delay in ms until the next visible text change, or {@code -1L} when static. */
    public static long nextChangeDelayMs(
            long startEpochS, long targetEpochS, Mode mode, RelativeStyle relStyle,
            String timeZone, String fallback, long nowWallMs) {
        return DateTextFormatter.nextChangeDelayMs(
                startEpochS, targetEpochS, mode, relStyle, timeZone, fallback, nowWallMs);
    }

    /** Formats a {@code nv.date_text} specification into {@code out} matching Rust {@code nativeview-date-text}. */
    public static void formatInto(
            long startEpochS, long targetEpochS, Mode mode, String fallback, long nowEpochS, StringBuilder out) {
        formatInto(startEpochS, targetEpochS, mode, RelativeStyle.COMPACT, "", "", fallback, nowEpochS, out);
    }

    /** Full formatter supporting {@link RelativeStyle#NATURAL}, timezone, and locale. */
    public static void formatInto(
            long startEpochS,
            long targetEpochS,
            Mode mode,
            RelativeStyle relativeStyle,
            String timeZone,
            String locale,
            String fallback,
            long nowEpochS,
            StringBuilder out) {
        final String fb = fallback == null ? "" : fallback;
        final RelativeStyle relStyle = relativeStyle == null ? RelativeStyle.COMPACT : relativeStyle;
        switch (mode) {
            case TIMER:
                if (targetEpochS != 0L) {
                    DateTextFormatter.writeHmsUnsigned(
                            DateTextFormatter.absDiffUnsigned(targetEpochS, nowEpochS), out);
                } else if (startEpochS != 0L) {
                    DateTextFormatter.writeHmsUnsigned(
                            DateTextFormatter.positiveDiffUnsigned(nowEpochS, startEpochS), out);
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
                DateTextFormatter.writeHmsUnsigned(
                        DateTextFormatter.positiveDiffUnsigned(targetEpochS, effectiveNow), out);
                break;
            case RELATIVE:
                if (targetEpochS == 0L && !fb.isEmpty()) {
                    out.append(fb);
                    return;
                }
                if (relStyle == RelativeStyle.NATURAL) {
                    DateTextFormatter.writeNaturalRelative(targetEpochS, nowEpochS, timeZone, locale, out);
                } else {
                    DateTextFormatter.writeCompactDurationUnsigned(
                            DateTextFormatter.absDiffUnsigned(targetEpochS, nowEpochS), out);
                }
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
                    DateTextFormatter.writeCompactDurationUnsigned(
                            DateTextFormatter.absDiffUnsigned(targetEpochS, nowEpochS), out);
                }
                break;
            case TIME:
                if (targetEpochS == 0L && !fb.isEmpty()) {
                    out.append(fb);
                    return;
                }
                final long localTimeS = DateTextFormatter.satAdd(
                        targetEpochS, DateTextFormatter.resolveOffsetSeconds(timeZone, targetEpochS));
                final int secsOfDay = (int) Math.floorMod(localTimeS, 86_400L);
                DateTextFormatter.appendTwoDigits(secsOfDay / 3_600, out);
                out.append(':');
                DateTextFormatter.appendTwoDigits((secsOfDay % 3_600) / 60, out);
                break;
            case DATE:
                if (targetEpochS == 0L && !fb.isEmpty()) {
                    out.append(fb);
                    return;
                }
                DateTextFormatter.writeUtcDate(
                        DateTextFormatter.satAdd(
                                targetEpochS, DateTextFormatter.resolveOffsetSeconds(timeZone, targetEpochS)),
                        out);
                break;
        }
    }

    /** Converts Unix {@code epochS} into UTC {@code {year, month, day, hour, minute, second}}. */
    public static long[] utcComponents(long epochS) {
        return DateTextFormatter.utcComponents(epochS);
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
        final String timeZone = decoded.timeZoneLen > 0
                ? reader.text(table, row, NvDateTextTables.DateText.TIME_ZONE)
                : "";
        final String locale = decoded.localeLen > 0
                ? reader.text(table, row, NvDateTextTables.DateText.LOCALE)
                : "";
        return fromRow(decoded, fallback, timeZone, locale);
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
}
