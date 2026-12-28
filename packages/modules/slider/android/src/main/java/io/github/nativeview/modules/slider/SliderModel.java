package io.github.nativeview.modules.slider;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.slider.generated.NvSliderPolicy;
import io.github.nativeview.modules.slider.generated.NvSliderTables;

/**
 * Pure Java range math, quantization, and row decoder for {@code nv.slider} matching
 * {@code nativeview-slider} Rust semantics, shared by Android Views and Jetpack Compose leaves.
 */
public final class SliderModel {
    public static final int PROGRESS_MAX = 10000;
    public static final float DISABLED_OPACITY = 0.5f;

    private final float value;
    private final float min;
    private final float max;
    private final float step;
    private final boolean disabled;
    private final boolean vertical;
    private final String label;
    private final boolean hasTint;
    private final int tintRgba;
    private final int style;
    private final boolean hasNeutralValue;
    private final float neutralValue;
    private final int tickCount;
    private final boolean snapToTicks;

    private SliderModel(
            float value,
            float min,
            float max,
            float step,
            boolean disabled,
            boolean vertical,
            String label,
            boolean hasTint,
            int tintRgba,
            int style,
            boolean hasNeutralValue,
            float neutralValue,
            int tickCount,
            boolean snapToTicks) {
        this.value = value;
        this.min = min;
        this.max = max;
        this.step = step;
        this.disabled = disabled;
        this.vertical = vertical;
        this.label = label;
        this.hasTint = hasTint;
        this.tintRgba = tintRgba;
        this.style = style;
        this.hasNeutralValue = hasNeutralValue;
        this.neutralValue = neutralValue;
        this.tickCount = tickCount;
        this.snapToTicks = snapToTicks;
    }

    /** Normalized lower bound (maps non-finite inputs to {@code 0f} and swaps inverted bounds). */
    public static float normalizeMin(float min, float max) {
        if (!Float.isFinite(min) || !Float.isFinite(max)) return 0f;
        final float lo = Math.min(min, max);
        return lo == 0f ? 0f : lo;
    }

    /** Normalized upper bound (maps non-finite inputs to {@code 0f} and swaps inverted bounds). */
    public static float normalizeMax(float min, float max) {
        if (!Float.isFinite(min) || !Float.isFinite(max)) return 0f;
        final float hi = Math.max(min, max);
        return hi == 0f ? 0f : hi;
    }

    /**
     * Clamps {@code value} into {@code [min, max]} and snaps to the {@code step} grid anchored at
     * {@code lo} ({@code hi} is always reachable), matching {@code quantize_slider_value}.
     */
    public static float quantize(float value, float min, float max, float step) {
        final float lo = normalizeMin(min, max);
        final float hi = normalizeMax(min, max);
        if (!Float.isFinite(value) || hi <= lo) return lo;
        final float clamped = Math.max(lo, Math.min(hi, value));
        if (!Float.isFinite(step) || step <= 0f || clamped >= hi) {
            return clamped == 0f ? 0f : clamped;
        }
        final double clamped64 = clamped;
        final double lo64 = lo;
        final double hi64 = hi;
        final double step64 = step;
        final double span64 = hi64 - lo64;
        if (!Double.isFinite(span64) || step64 < span64 * 1e-7) {
            return clamped == 0f ? 0f : clamped;
        }
        final double steps = Math.floor((clamped64 - lo64) / step64 + 0.5);
        double grid = Math.max(lo64, Math.min(hi64, lo64 + steps * step64));
        if (grid < hi64 && (hi64 - clamped64) < Math.abs(clamped64 - grid)) {
            grid = hi64;
        }
        final float snapped = (float) grid;
        return snapped == 0f ? 0f : snapped;
    }

    /** Computes normalized {@code [0f, 1f]} fraction matching {@code slider_fraction}. */
    public static float fraction(float value, float min, float max) {
        if (!Float.isFinite(value)) return 0f;
        final float lo = normalizeMin(min, max);
        final float hi = normalizeMax(min, max);
        if (hi <= lo) return 0f;
        final double lo64 = lo;
        final double hi64 = hi;
        final double span = hi64 - lo64;
        final double frac;
        if (Double.isFinite(span) && span > 0.0) {
            frac = (value - lo64) / span;
        } else {
            frac = (value * 0.5 - lo64 * 0.5) / (hi64 * 0.5 - lo64 * 0.5);
        }
        final float clamped = (float) Math.max(0.0, Math.min(1.0, frac));
        return clamped == 0f ? 0f : clamped;
    }

    /** Maps a slider value to an integer SeekBar progress in {@code [0, PROGRESS_MAX]}. */
    public static int valueToProgress(float value, float min, float max) {
        final float frac = fraction(value, min, max);
        return Math.max(0, Math.min(PROGRESS_MAX, Math.round(frac * PROGRESS_MAX)));
    }

    /** Maps a SeekBar progress in {@code [0, PROGRESS_MAX]} back to a quantized value in {@code [min, max]}. */
    public static float progressToValue(int progress, float min, float max, float step) {
        return progressToValue(progress, min, max, step, 0, false);
    }

    /**
     * Maps a SeekBar progress in {@code [0, PROGRESS_MAX]} back to a quantized value in
     * {@code [min, max]}, snapping strictly to {@code tickCount} ticks when
     * {@code snapToTicks && tickCount >= 2}.
     */
    public static float progressToValue(
            int progress, float min, float max, float step, int tickCount, boolean snapToTicks) {
        final float lo = normalizeMin(min, max);
        final float hi = normalizeMax(min, max);
        if (hi <= lo) return lo;
        final int clampedP = Math.max(0, Math.min(PROGRESS_MAX, progress));
        final double t = clampedP / (double) PROGRESS_MAX;
        final float raw = (float) (lo + (hi - (double) lo) * t);
        return quantizeTicks(raw, lo, hi, step, tickCount, snapToTicks);
    }

    /** Computes keyboard/TalkBack {@code SeekBar.setKeyProgressIncrement} derived from {@code step}. */
    public static int keyProgressIncrement(float min, float max, float step) {
        return keyProgressIncrement(min, max, step, 0, false);
    }

    /**
     * Computes keyboard/TalkBack {@code SeekBar.setKeyProgressIncrement} derived from
     * {@code tickCount} when {@code snapToTicks && tickCount >= 2}, or {@code step} otherwise.
     */
    public static int keyProgressIncrement(
            float min, float max, float step, int tickCount, boolean snapToTicks) {
        final float lo = normalizeMin(min, max);
        final float hi = normalizeMax(min, max);
        if (hi <= lo) return 1;
        if (snapToTicks && tickCount >= 2) {
            final long raw = Math.round((double) PROGRESS_MAX / (double) (tickCount - 1));
            return (int) Math.max(1L, Math.min((long) PROGRESS_MAX, raw));
        }
        final double span = (double) hi - (double) lo;
        if (!Float.isFinite(step) || step <= 0f || !Double.isFinite(span) || span <= 0.0) {
            return PROGRESS_MAX / 10;
        }
        final long raw = (long) Math.floor(((double) step / span) * PROGRESS_MAX + 0.5);
        return (int) Math.max(1L, Math.min((long) PROGRESS_MAX, raw));
    }

    /**
     * Computes Apple-style asymptotic rubber-band edge stretch in logical px matching Rust
     * {@code nativeview_slider::rubber_band_stretch}.
     */
    public static float rubberBandStretch(float overscrollPx, float limitPx) {
        if (!Float.isFinite(overscrollPx) || !Float.isFinite(limitPx) || limitPx <= 0f || overscrollPx == 0f) {
            return 0f;
        }
        final double c = NvSliderPolicy.SLIDER_FLUID_RUBBER_BAND_COEFF_MILLE / 1000.0;
        final double absX = Math.abs((double) overscrollPx);
        final double d = limitPx;
        final double mag = (absX * d * c) / (d + c * absX);
        final float signed = (float) (overscrollPx < 0f ? -mag : mag);
        return signed == 0f ? 0f : signed;
    }

    /**
     * Computes volume-conserving fluid capsule cross-axis thickness in logical px matching Rust
     * {@code nativeview_slider::fluid_track_thickness}.
     */
    public static float fluidTrackThickness(
            float restingPx, float expandedPx, float activeT, float stretchRatio) {
        if (!Float.isFinite(restingPx) || !Float.isFinite(expandedPx)) {
            return 0f;
        }
        final float t = Float.isFinite(activeT) ? Math.max(0f, Math.min(1f, activeT)) : 0f;
        final float sr = Float.isFinite(stretchRatio)
                ? Math.max(0f, Math.min(1f, Math.abs(stretchRatio)))
                : 0f;
        final float base = restingPx + (expandedPx - restingPx) * t;
        final float thinning = NvSliderPolicy.SLIDER_FLUID_THINNING_MILLE / 1000f;
        final float thickness = Math.max(1f, base * (1f - thinning * sr));
        return thickness == 0f ? 0f : thickness;
    }

    /**
     * Computes normalized {@code [0f, 1f]} neutral anchor fraction matching Rust
     * {@code nativeview_slider::slider_neutral_fraction}, or {@code null} when absent/invalid.
     */
    public static Float neutralFraction(
            boolean hasNeutralValue, float neutralValue, float min, float max) {
        if (!hasNeutralValue || !Float.isFinite(neutralValue)) {
            return null;
        }
        final float lo = normalizeMin(min, max);
        final float hi = normalizeMax(min, max);
        if (hi <= lo) {
            return null;
        }
        return fraction(neutralValue, lo, hi);
    }

    /**
     * Computes normalized {@code [start, end]} active fill span in {@code [0f, 1f]} matching Rust
     * {@code nativeview_slider::slider_fill_span}.
     */
    public static float[] fillSpan(float valueFraction, Float neutralFraction) {
        final float[] out = new float[2];
        fillSpan(valueFraction, neutralFraction, out);
        return out;
    }

    /** Zero-allocation overload of {@link #fillSpan(float, Float)} writing {@code [start, end]}. */
    public static void fillSpan(float valueFraction, Float neutralFraction, float[] outStartEnd) {
        final float v = Float.isFinite(valueFraction) ? Math.max(0f, Math.min(1f, valueFraction)) : 0f;
        if (neutralFraction != null && Float.isFinite(neutralFraction)) {
            final float nc = Math.max(0f, Math.min(1f, neutralFraction));
            if (nc <= v) {
                outStartEnd[0] = nc;
                outStartEnd[1] = v;
            } else {
                outStartEnd[0] = v;
                outStartEnd[1] = nc;
            }
        } else {
            outStartEnd[0] = 0f;
            outStartEnd[1] = v;
        }
    }

    /**
     * Computes normalized {@code [0f, 1f]} position of tick {@code index} within {@code tickCount}
     * evenly spaced ticks matching Rust {@code nativeview_slider::slider_tick_fraction}.
     */
    public static float tickFraction(int index, int tickCount) {
        if (tickCount < 2) {
            return 0f;
        }
        final int idx = Math.max(0, Math.min(tickCount - 1, index));
        final float frac = (float) ((double) idx / (double) (tickCount - 1));
        return frac == 0f ? 0f : frac;
    }

    /**
     * Quantizes {@code value} snapping strictly to {@code tickCount} evenly spaced ticks when
     * {@code snapToTicks && tickCount >= 2}, or falling back to {@link #quantize} otherwise,
     * matching Rust {@code nativeview_slider::quantize_slider_ticks}.
     */
    public static float quantizeTicks(
            float value, float min, float max, float step, int tickCount, boolean snapToTicks) {
        if (snapToTicks && tickCount >= 2) {
            final float lo = normalizeMin(min, max);
            final float hi = normalizeMax(min, max);
            if (!Float.isFinite(value) || hi <= lo) {
                return lo;
            }
            final float clamped = Math.max(lo, Math.min(hi, value));
            final double intervals = tickCount - 1;
            final double lo64 = lo;
            final double hi64 = hi;
            final double frac = Math.max(0.0, Math.min(1.0, (clamped - lo64) / (hi64 - lo64)));
            final double idx = Math.max(0.0, Math.min(intervals, Math.floor(frac * intervals + 0.5)));
            final float snapped;
            if (idx >= intervals) {
                snapped = hi;
            } else if (idx <= 0.0) {
                snapped = lo;
            } else {
                snapped = (float) (lo64 + (hi64 - lo64) * (idx / intervals));
            }
            return snapped == 0f ? 0f : snapped;
        }
        return quantize(value, min, max, step);
    }

    /** Returns the resolved active fill RGBA word from {@code tint} or generated {@link NvSliderPolicy}. */
    public static int activeFillRgba(boolean hasTint, int tintRgba) {
        return hasTint ? tintRgba : (int) NvSliderPolicy.SLIDER_FILL_RGBA;
    }

    /** Default primary-axis length in logical dp from generated {@link NvSliderPolicy}. */
    public static float defaultLengthDp() {
        return (float) NvSliderPolicy.SLIDER_DEFAULT_LENGTH_PX;
    }

    /** Default cross-axis thickness in logical dp from generated {@link NvSliderPolicy}. */
    public static float defaultThicknessDp() {
        return (float) NvSliderPolicy.SLIDER_THICKNESS_PX;
    }

    /** Default rail thickness in logical dp from generated {@link NvSliderPolicy}. */
    public static float defaultRailThicknessDp() {
        return (float) NvSliderPolicy.SLIDER_RAIL_THICKNESS_PX;
    }

    /** Default thumb diameter in logical dp from generated {@link NvSliderPolicy}. */
    public static float defaultThumbDiameterDp() {
        return (float) NvSliderPolicy.SLIDER_THUMB_DIAMETER_PX;
    }

    /** Default resting fluid capsule thickness in logical dp from generated {@link NvSliderPolicy}. */
    public static float defaultFluidRestThicknessDp() {
        return (float) NvSliderPolicy.SLIDER_FLUID_REST_THICKNESS_PX;
    }

    /** Default expanded fluid capsule thickness in logical dp from generated {@link NvSliderPolicy}. */
    public static float defaultFluidExpandedThicknessDp() {
        return (float) NvSliderPolicy.SLIDER_FLUID_EXPANDED_THICKNESS_PX;
    }

    /** Default maximum fluid edge stretch in logical dp from generated {@link NvSliderPolicy}. */
    public static float defaultFluidStretchLimitDp() {
        return (float) NvSliderPolicy.SLIDER_FLUID_STRETCH_LIMIT_PX;
    }

    /** Default flanking icon nudge displacement in logical dp from generated {@link NvSliderPolicy}. */
    public static float defaultFluidIconNudgeDp() {
        return (float) NvSliderPolicy.SLIDER_FLUID_ICON_NUDGE_PX;
    }

    /** Default tick mark diameter in logical dp from generated {@link NvSliderPolicy}. */
    public static float defaultTickDiameterDp() {
        return (float) NvSliderPolicy.SLIDER_TICK_DIAMETER_PX;
    }

    /** Default thumb fill RGBA word from generated {@link NvSliderPolicy}. */
    public static int defaultThumbRgba() {
        return (int) NvSliderPolicy.SLIDER_THUMB_RGBA;
    }

    /** Default dark-mode inactive track RGBA word from generated {@link NvSliderPolicy}. */
    public static int defaultDarkTrackRgba() {
        return (int) NvSliderPolicy.SLIDER_DARK_TRACK_RGBA;
    }

    /** Default thumb border RGBA word from generated {@link NvSliderPolicy}. */
    public static int defaultThumbBorderRgba() {
        return (int) NvSliderPolicy.SLIDER_THUMB_BORDER_RGBA;
    }

    /** Default dark-mode thumb border RGBA word from generated {@link NvSliderPolicy}. */
    public static int defaultDarkThumbBorderRgba() {
        return (int) NvSliderPolicy.SLIDER_DARK_THUMB_BORDER_RGBA;
    }

    /** Default disabled muted RGBA word from generated {@link NvSliderPolicy}. */
    public static int defaultDisabledRgba() {
        return (int) NvSliderPolicy.SLIDER_DISABLED_RGBA;
    }

    /** Decodes the {@code nv.slider} row for {@code nodeIndex}, or {@code null} if absent. */
    public static SliderModel decode(SceneReader scene, TableReader table, int nodeIndex) {
        if (scene == null || table == null || nodeIndex <= 0) return null;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return null;
        final float value = table.f32(row, NvSliderTables.Slider.VALUE);
        final float min = table.f32(row, NvSliderTables.Slider.MIN);
        final float max = table.f32(row, NvSliderTables.Slider.MAX);
        final float step = table.f32(row, NvSliderTables.Slider.STEP);
        final boolean disabled = table.bool(row, NvSliderTables.Slider.DISABLED);
        final boolean vertical = table.bool(row, NvSliderTables.Slider.VERTICAL);
        final String label = scene.text(table, row, NvSliderTables.Slider.LABEL);
        final boolean hasTint = table.isPresent(row, NvSliderTables.Slider.TINT);
        final int tintRgba = hasTint ? table.color(row, NvSliderTables.Slider.TINT) : 0;
        final int style = table.u32(row, NvSliderTables.Slider.STYLE);
        final boolean hasNeutralValue = table.isPresent(row, NvSliderTables.Slider.NEUTRAL_VALUE);
        final float neutralValue = hasNeutralValue
                ? table.f32(row, NvSliderTables.Slider.NEUTRAL_VALUE)
                : 0f;
        final int tickCount = table.u32(row, NvSliderTables.Slider.TICK_COUNT) & 0xFFFF;
        final boolean snapToTicks = table.bool(row, NvSliderTables.Slider.SNAP_TO_TICKS);
        return new SliderModel(
                value,
                min,
                max,
                step,
                disabled,
                vertical,
                label != null ? label : "",
                hasTint,
                tintRgba,
                style,
                hasNeutralValue,
                neutralValue,
                tickCount,
                snapToTicks);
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

    public float step() {
        return step;
    }

    public boolean disabled() {
        return disabled;
    }

    public boolean vertical() {
        return vertical;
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

    public int style() {
        return style;
    }

    public boolean isFluid() {
        return style == NvSliderTables.Values.SliderStyle.FLUID;
    }

    public boolean hasNeutralValue() {
        return hasNeutralValue;
    }

    public float neutralValue() {
        return neutralValue;
    }

    public int tickCount() {
        return tickCount;
    }

    public boolean snapToTicks() {
        return snapToTicks;
    }
}
