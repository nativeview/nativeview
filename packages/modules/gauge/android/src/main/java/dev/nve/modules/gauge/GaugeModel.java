package dev.nve.modules.gauge;

import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveModuleTables;
import java.util.Objects;

/**
 * Pure-JVM decoded model for an {@code nve.gauge} table row with exact {@code f64}-safe clamping
 * parity against {@code nve_gauge::Gauge::normalize}.
 */
public final class GaugeModel {

    /** Visual presentation style matching {@code nve_gauge::GaugeStyle}. */
    public enum Style {
        CIRCULAR(NveModuleTables.Values.GaugeStyle.CIRCULAR),
        CIRCULAR_CAPACITY(NveModuleTables.Values.GaugeStyle.CIRCULAR_CAPACITY),
        LINEAR(NveModuleTables.Values.GaugeStyle.LINEAR),
        LINEAR_CAPACITY(NveModuleTables.Values.GaugeStyle.LINEAR_CAPACITY);

        public final int wireValue;

        Style(int wireValue) {
            this.wireValue = wireValue;
        }

        public boolean isCircular() {
            return this == CIRCULAR || this == CIRCULAR_CAPACITY;
        }

        public boolean isLinear() {
            return this == LINEAR || this == LINEAR_CAPACITY;
        }

        public boolean isCapacity() {
            return this == CIRCULAR_CAPACITY || this == LINEAR_CAPACITY;
        }

        public static Style fromWire(int raw) {
            switch (raw) {
                case NveModuleTables.Values.GaugeStyle.CIRCULAR_CAPACITY:
                    return CIRCULAR_CAPACITY;
                case NveModuleTables.Values.GaugeStyle.LINEAR:
                    return LINEAR;
                case NveModuleTables.Values.GaugeStyle.LINEAR_CAPACITY:
                    return LINEAR_CAPACITY;
                case NveModuleTables.Values.GaugeStyle.CIRCULAR:
                default:
                    return CIRCULAR;
            }
        }
    }

    private final float value;
    private final float min;
    private final float max;
    private final Style style;
    private final String label;
    private final String valueText;
    private final boolean hasTint;
    private final int tintRgba;

    public GaugeModel(
            float value,
            float min,
            float max,
            Style style,
            String label,
            String valueText,
            boolean hasTint,
            int tintRgba) {
        this.value = value;
        this.min = min;
        this.max = max;
        this.style = Objects.requireNonNull(style, "style");
        this.label = label == null ? "" : label;
        this.valueText = valueText == null ? "" : valueText;
        this.hasTint = hasTint;
        this.tintRgba = hasTint ? tintRgba : 0;
    }

    public float value() {
        return value;
    }

    public float min() {
        return min;
    }

    public float max() {
        return max;
    }

    public Style style() {
        return style;
    }

    public String label() {
        return label;
    }

    public String valueText() {
        return valueText;
    }

    public boolean hasTint() {
        return hasTint;
    }

    /** Packed RGBA8888 tint word (0 when {@link #hasTint()} is {@code false}). */
    public int tintRgba() {
        return tintRgba;
    }

    /**
     * Normalizes {@code value} within {@code [min, max]} into {@code [0.0, 1.0]}.
     *
     * <p>Returns {@code +0.0f} if any operand is non-finite ({@code NaN}, {@code ±Infinity}) or
     * {@code max <= min}. Uses {@code double} arithmetic internally so extreme bounds
     * ({@code -Float.MAX_VALUE..Float.MAX_VALUE}) never overflow, and canonicalizes {@code -0.0f}
     * to {@code +0.0f}.
     */
    public static float normalize(float value, float min, float max) {
        if (!Float.isFinite(value) || !Float.isFinite(min) || !Float.isFinite(max) || max <= min) {
            return 0.0f;
        }
        final double span = (double) max - (double) min;
        if (!Double.isFinite(span) || span <= 0.0) {
            return 0.0f;
        }
        final double ratio = ((double) value - (double) min) / span;
        final double clamped = Math.max(0.0, Math.min(1.0, ratio));
        final float result = (float) clamped;
        return result == 0.0f ? 0.0f : result;
    }

    /** Normalized fraction in {@code [0.0, 1.0]}. */
    public float normalizedFraction() {
        return normalize(value, min, max);
    }

    /** Scales {@link #normalizedFraction()} into an integer in {@code [0, maxSteps]}. */
    public int scaledProgress(int maxSteps) {
        if (maxSteps <= 0) return 0;
        final int step = Math.round(normalizedFraction() * maxSteps);
        return Math.max(0, Math.min(maxSteps, step));
    }

    /** Decodes the {@code nve.gauge} row attached to {@code node} in {@code reader}. */
    public static GaugeModel decode(SceneReader reader, int node) {
        if (reader == null) return null;
        return decode(reader, reader.findTable(NveModuleTables.Gauge.KEY), node);
    }

    /** Decodes the {@code nve.gauge} row of {@code node} using an already-resolved {@link TableReader}. */
    public static GaugeModel decode(SceneReader reader, TableReader table, int node) {
        if (reader == null
                || table == null
                || !NveModuleTables.Gauge.KEY.equals(table.key())
                || table.words() < NveModuleTables.Gauge.WORDS) {
            return null;
        }
        final int row = reader.rowOf(table, node);
        if (row < 0) return null;
        final float value = table.f32(row, NveModuleTables.Gauge.VALUE);
        final float min = table.f32(row, NveModuleTables.Gauge.MIN);
        final float max = table.f32(row, NveModuleTables.Gauge.MAX);
        final Style style = Style.fromWire(table.u32(row, NveModuleTables.Gauge.STYLE));
        final String label = reader.text(table, row, NveModuleTables.Gauge.LABEL);
        final String valueText = reader.text(table, row, NveModuleTables.Gauge.VALUE_TEXT);
        final boolean hasTint = table.isPresent(row, NveModuleTables.Gauge.TINT);
        final int tintRgba = hasTint ? table.color(row, NveModuleTables.Gauge.TINT) : 0;
        return new GaugeModel(value, min, max, style, label, valueText, hasTint, tintRgba);
    }
}
