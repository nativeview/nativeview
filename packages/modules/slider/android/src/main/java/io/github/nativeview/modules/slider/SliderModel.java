package io.github.nativeview.modules.slider;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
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

    private SliderModel(
            float value,
            float min,
            float max,
            float step,
            boolean disabled,
            boolean vertical,
            String label,
            boolean hasTint,
            int tintRgba) {
        this.value = value;
        this.min = min;
        this.max = max;
        this.step = step;
        this.disabled = disabled;
        this.vertical = vertical;
        this.label = label;
        this.hasTint = hasTint;
        this.tintRgba = tintRgba;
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
        final float lo = normalizeMin(min, max);
        final float hi = normalizeMax(min, max);
        if (hi <= lo) return lo;
        final int clampedP = Math.max(0, Math.min(PROGRESS_MAX, progress));
        final double t = clampedP / (double) PROGRESS_MAX;
        final float raw = (float) (lo + (hi - (double) lo) * t);
        return quantize(raw, lo, hi, step);
    }

    /** Computes keyboard/TalkBack {@code SeekBar.setKeyProgressIncrement} derived from {@code step}. */
    public static int keyProgressIncrement(float min, float max, float step) {
        final float lo = normalizeMin(min, max);
        final float hi = normalizeMax(min, max);
        if (hi <= lo) return 1;
        final double span = (double) hi - (double) lo;
        if (!Float.isFinite(step) || step <= 0f || !Double.isFinite(span) || span <= 0.0) {
            return PROGRESS_MAX / 10;
        }
        final long raw = (long) Math.floor(((double) step / span) * PROGRESS_MAX + 0.5);
        return (int) Math.max(1L, Math.min((long) PROGRESS_MAX, raw));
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

    /** Default thumb fill RGBA word from generated {@link NvSliderPolicy}. */
    public static int defaultThumbRgba() {
        return (int) NvSliderPolicy.SLIDER_THUMB_RGBA;
    }

    /** Default thumb border RGBA word from generated {@link NvSliderPolicy}. */
    public static int defaultThumbBorderRgba() {
        return (int) NvSliderPolicy.SLIDER_THUMB_BORDER_RGBA;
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
        return new SliderModel(
                value, min, max, step, disabled, vertical, label != null ? label : "", hasTint, tintRgba);
    }

    /**
     * Returns {@code true} when {@code nodeIndex} owns at least one visual child that should defer
     * standalone slider rendering, skipping inline, hoisted, and {@code display:none} children.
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
}
