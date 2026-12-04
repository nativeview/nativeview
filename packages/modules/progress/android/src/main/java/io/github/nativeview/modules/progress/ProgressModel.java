package io.github.nativeview.modules.progress;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.progress.generated.NvProgressTables;

/**
 * Pure-JVM decoded model for an {@code nv.progress} table row with exact overflow-safe fraction
 * parity against {@code nativeview_progress::Progress::compute_fraction}.
 */
public final class ProgressModel {
    private final float value;
    private final float total;
    private final boolean indeterminate;
    private final boolean countsDown;
    private final long timerStartS;
    private final long timerEndS;
    private final boolean hasTint;
    private final int tintRgba;

    public ProgressModel(
            float value,
            float total,
            boolean indeterminate,
            boolean countsDown,
            long timerStartS,
            long timerEndS,
            boolean hasTint,
            int tintRgba) {
        this.value = value;
        this.total = total;
        this.indeterminate = indeterminate;
        this.countsDown = countsDown;
        this.timerStartS = timerStartS;
        this.timerEndS = timerEndS;
        this.hasTint = hasTint;
        this.tintRgba = hasTint ? tintRgba : 0;
    }

    public float value() {
        return value;
    }

    public float total() {
        return total;
    }

    public boolean isIndeterminate() {
        return indeterminate;
    }

    public boolean countsDown() {
        return countsDown;
    }

    public long timerStartS() {
        return timerStartS;
    }

    public long timerEndS() {
        return timerEndS;
    }

    public static boolean isTimeVarying(boolean indeterminate, long timerStartS, long timerEndS) {
        return !indeterminate && timerEndS > timerStartS;
    }

    public boolean hasTimerInterval() {
        return isTimeVarying(indeterminate, timerStartS, timerEndS);
    }

    public boolean hasTint() {
        return hasTint;
    }

    /** Packed RGBA8888 tint word (0 when {@link #hasTint()} is {@code false}). */
    public int tintRgba() {
        return tintRgba;
    }

    /**
     * Zero-allocation primitive variant of {@link #computeFraction}: returns fraction in
     * {@code [0.0, 1.0]} at {@code nowEpochS}, or {@link Float#NaN} when {@code indeterminate}.
     */
    public static float computeFractionOrNaN(
            float value,
            float total,
            boolean indeterminate,
            boolean countsDown,
            long timerStartS,
            long timerEndS,
            long nowEpochS) {
        if (indeterminate) {
            return Float.NaN;
        }
        final float frac;
        if (timerEndS > timerStartS) {
            if (nowEpochS <= timerStartS) {
                frac = 0.0f;
            } else if (nowEpochS >= timerEndS) {
                frac = 1.0f;
            } else {
                // Both differences are strictly positive unsigned 64-bit values even across Long.MIN_VALUE..Long.MAX_VALUE.
                final long span = timerEndS - timerStartS;
                final long elapsed = nowEpochS - timerStartS;
                frac = (float) (unsignedLongToDouble(elapsed) / unsignedLongToDouble(span));
            }
        } else {
            if (!Float.isFinite(value) || !Float.isFinite(total) || total <= 0.0f) {
                return 0.0f;
            }
            frac = (float) Math.max(0.0, Math.min(1.0, (double) value / (double) total));
        }
        final float resolved = countsDown ? (1.0f - frac) : frac;
        return resolved == 0.0f ? 0.0f : resolved;
    }

    /**
     * Evaluates the progress fraction in {@code [0.0, 1.0]} at {@code nowEpochS}, or {@code null}
     * when {@code indeterminate} is {@code true}.
     */
    public static Float computeFraction(
            float value,
            float total,
            boolean indeterminate,
            boolean countsDown,
            long timerStartS,
            long timerEndS,
            long nowEpochS) {
        final float resolved = computeFractionOrNaN(
                value, total, indeterminate, countsDown, timerStartS, timerEndS, nowEpochS);
        return Float.isNaN(resolved) ? null : resolved;
    }

    /** Evaluates this row's fraction at {@code effectiveEpochS}, or {@code null} if indeterminate. */
    public Float fractionAt(long effectiveEpochS) {
        return computeFraction(value, total, indeterminate, countsDown, timerStartS, timerEndS, effectiveEpochS);
    }

    /** Scales {@link #fractionAt(long)} into {@code [0, maxSteps]}, or {@code -1} when indeterminate. */
    public int scaledProgress(long effectiveEpochS, int maxSteps) {
        final Float frac = fractionAt(effectiveEpochS);
        if (frac == null) return -1;
        if (maxSteps <= 0) return 0;
        final int step = Math.round(frac * maxSteps);
        return Math.max(0, Math.min(maxSteps, step));
    }

    /** Decodes the {@code nv.progress} row attached to {@code node} in {@code reader}. */
    public static ProgressModel decode(SceneReader reader, int node) {
        if (reader == null) return null;
        return decode(reader, reader.findTable(NvProgressTables.Progress.KEY), node);
    }

    /** Decodes the {@code nv.progress} row of {@code node} using an already-resolved {@link TableReader}. */
    public static ProgressModel decode(SceneReader reader, TableReader table, int node) {
        if (reader == null
                || table == null
                || !NvProgressTables.Progress.KEY.equals(table.key())
                || table.words() < NvProgressTables.Progress.WORDS) {
            return null;
        }
        final int row = reader.rowOf(table, node);
        if (row < 0) return null;
        final float value = table.f32(row, NvProgressTables.Progress.VALUE);
        final float total = table.f32(row, NvProgressTables.Progress.TOTAL);
        final boolean indeterminate = table.bool(row, NvProgressTables.Progress.INDETERMINATE);
        final boolean countsDown = table.bool(row, NvProgressTables.Progress.COUNTS_DOWN);
        final long startS = table.i64(row, NvProgressTables.Progress.TIMER_START_S);
        final long endS = table.i64(row, NvProgressTables.Progress.TIMER_END_S);
        final boolean hasTint = table.isPresent(row, NvProgressTables.Progress.TINT);
        final int tintRgba = hasTint ? table.color(row, NvProgressTables.Progress.TINT) : 0;
        return new ProgressModel(value, total, indeterminate, countsDown, startS, endS, hasTint, tintRgba);
    }

    private static double unsignedLongToDouble(long u) {
        return u >= 0L ? (double) u : ((double) (u >>> 1) * 2.0 + (u & 1L));
    }
}
