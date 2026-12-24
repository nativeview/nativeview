package io.github.nativeview.modules.gauge;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.gauge.generated.NvGaugeTables;
import java.util.Objects;

/**
 * Pure-JVM decoded model for an {@code nv.gauge} table row with exact {@code f64}-safe clamping
 * parity against {@code nativeview_gauge::Gauge::normalize}.
 */
public final class GaugeModel {

    /** Visual presentation style matching {@code nativeview_gauge::GaugeStyle}. */
    public enum Style {
        CIRCULAR(NvGaugeTables.Values.GaugeStyle.CIRCULAR),
        CIRCULAR_CAPACITY(NvGaugeTables.Values.GaugeStyle.CIRCULAR_CAPACITY),
        LINEAR(NvGaugeTables.Values.GaugeStyle.LINEAR),
        LINEAR_CAPACITY(NvGaugeTables.Values.GaugeStyle.LINEAR_CAPACITY);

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
                case NvGaugeTables.Values.GaugeStyle.CIRCULAR_CAPACITY:
                    return CIRCULAR_CAPACITY;
                case NvGaugeTables.Values.GaugeStyle.LINEAR:
                    return LINEAR;
                case NvGaugeTables.Values.GaugeStyle.LINEAR_CAPACITY:
                    return LINEAR_CAPACITY;
                case NvGaugeTables.Values.GaugeStyle.CIRCULAR:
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

    /** Creates a {@link GaugeModel} from a generated {@link NvGaugeTables.Gauge.Row} and resolved strings. */
    public static GaugeModel fromRow(NvGaugeTables.Gauge.Row row, String label, String valueText) {
        Objects.requireNonNull(row, "row");
        final boolean hasTint = row.tint != null;
        return new GaugeModel(
                row.value,
                row.min,
                row.max,
                Style.fromWire(row.style),
                label,
                valueText,
                hasTint,
                hasTint ? row.tint : 0);
    }

    /** Decodes the {@code nv.gauge} row attached to {@code node} in {@code reader}. */
    public static GaugeModel decode(SceneReader reader, int node) {
        if (reader == null) return null;
        return decode(reader, reader.findTable(NvGaugeTables.Gauge.KEY), node);
    }

    /** Decodes the {@code nv.gauge} row of {@code node} using an already-resolved {@link TableReader}. */
    public static GaugeModel decode(SceneReader reader, TableReader table, int node) {
        if (reader == null
                || table == null
                || !NvGaugeTables.Gauge.KEY.equals(table.key())
                || table.words() < NvGaugeTables.Gauge.WORDS) {
            return null;
        }
        final int row = reader.rowOf(table, node);
        if (row < 0) return null;
        final NvGaugeTables.Gauge.Row decoded = NvGaugeTables.Gauge.Row.decode(table, row);
        final String label = reader.text(table, row, NvGaugeTables.Gauge.LABEL);
        final String valueText = reader.text(table, row, NvGaugeTables.Gauge.VALUE_TEXT);
        return fromRow(decoded, label, valueText);
    }
}
