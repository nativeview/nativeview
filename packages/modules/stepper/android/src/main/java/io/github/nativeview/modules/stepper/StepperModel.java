package io.github.nativeview.modules.stepper;

import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.stepper.generated.NvStepperPolicy;
import io.github.nativeview.modules.stepper.generated.NvStepperTables;

/**
 * Pure Java grid-aligned {@code f64} stepper math, IEEE-754 {@code f32} payload codec, row
 * decoder, and single-source {@link NvStepperPolicy} helpers for {@code nv.stepper}, shared by
 * Android Views and Jetpack Compose.
 */
public final class StepperModel {
    public static final float DISABLED_OPACITY =
            NvStepperPolicy.STEPPER_DISABLED_ALPHA_PCT / 100f;
    public static final float BOUNDARY_DISABLED_ALPHA = 0.38f;

    private final float value;
    private final float min;
    private final float max;
    private final float step;
    private final boolean wraps;
    private final boolean disabled;
    private final String label;
    private final boolean hasTint;
    private final int tintRgba;

    private StepperModel(
            float value,
            float min,
            float max,
            float step,
            boolean wraps,
            boolean disabled,
            String label,
            boolean hasTint,
            int tintRgba) {
        this.value = value;
        this.min = min;
        this.max = max;
        this.step = step;
        this.wraps = wraps;
        this.disabled = disabled;
        this.label = label;
        this.hasTint = hasTint;
        this.tintRgba = tintRgba;
    }

    private static float canonicalZero(float v) {
        return v == 0f ? 0f : v;
    }

    private static double roundHalfAwayFromZero(double x) {
        return x >= 0.0 ? Math.floor(x + 0.5) : Math.ceil(x - 0.5);
    }

    /** Encodes a stepper {@code float} into an inline {@code payload[0]} word, canonicalizing {@code -0.0f}. */
    public static int encodeStepperValue(float v) {
        return Float.floatToRawIntBits(canonicalZero(v));
    }

    /** Decodes a finite stepper {@code float} from {@code payload[0]}, or {@code null} if non-finite. */
    public static Float decodeStepperValue(int word) {
        final float v = Float.intBitsToFloat(word);
        return Float.isFinite(v) ? canonicalZero(v) : null;
    }

    /** Returns normalized finite lower bound of {@code (min, max)} ({@code 0.0f} if non-finite). */
    public static float normalizeMin(float min, float max) {
        if (!Float.isFinite(min) || !Float.isFinite(max)) return 0f;
        return canonicalZero(Math.min(min, max));
    }

    /** Returns normalized finite upper bound of {@code (min, max)} ({@code 0.0f} if non-finite). */
    public static float normalizeMax(float min, float max) {
        if (!Float.isFinite(min) || !Float.isFinite(max)) return 0f;
        return canonicalZero(Math.max(min, max));
    }

    /** Normalizes {@code step}, falling back to {@code 1.0f} for non-finite or non-positive values. */
    public static float normalizeStep(float step) {
        return (Float.isFinite(step) && step > 0f) ? step : 1f;
    }

    /** Clamps {@code value} into normalized {@code [min, max]}, mapping non-finite values to {@code lo}. */
    public static float clampValue(float value, float min, float max) {
        final float lo = normalizeMin(min, max);
        final float hi = normalizeMax(min, max);
        if (!Float.isFinite(value) || hi <= lo) return lo;
        final float clamped = Math.max(lo, Math.min(hi, value));
        return canonicalZero(clamped);
    }

    /**
     * Grid-aligned {@code double} stepping matching Rust {@code nativeview_stepper::step_stepper_value}
     * so decimal steps like {@code 0.1} reach exact {@code min}/{@code max} without float drift.
     */
    public static Float stepValue(
            float current, float min, float max, float step, boolean wraps, int deltaSteps) {
        if (deltaSteps == 0) return null;
        final float lo = normalizeMin(min, max);
        final float hi = normalizeMax(min, max);
        if (hi <= lo) return null;
        final float cur = clampValue(current, lo, hi);
        final float st = normalizeStep(step);
        final double lo64 = lo;
        final double hi64 = hi;
        final double cur64 = cur;
        final double st64 = st;
        final double span64 = hi64 - lo64;
        final double eps = Math.min(1e-5 * Math.max(st64, 1e-6), span64 * 0.25);

        final double target;
        if (Double.isFinite(span64) && st64 >= span64 * 1e-7) {
            final double kCur = (cur64 - lo64) / st64;
            final double kRound = roundHalfAwayFromZero(kCur);
            if (Math.abs(kCur - kRound) <= 1e-4) {
                target = lo64 + (kRound + (double) deltaSteps) * st64;
            } else {
                target = cur64 + (double) deltaSteps * st64;
            }
        } else {
            target = cur64 + (double) deltaSteps * st64;
        }

        final boolean atHi = (hi64 - cur64) <= eps;
        final boolean atLo = (cur64 - lo64) <= eps;

        final double next64;
        if (deltaSteps > 0) {
            if (atHi) {
                next64 = wraps ? lo64 : hi64;
            } else if (target >= hi64 - eps) {
                next64 = hi64;
            } else {
                next64 = Math.max(lo64, Math.min(hi64, target));
            }
        } else {
            if (atLo) {
                next64 = wraps ? hi64 : lo64;
            } else if (target <= lo64 + eps) {
                next64 = lo64;
            } else {
                next64 = Math.max(lo64, Math.min(hi64, target));
            }
        }

        final float next = canonicalZero((float) next64);
        return next == cur ? null : next;
    }

    /** Returns {@code true} when decrementing from {@code current} is permitted. */
    public static boolean canDecrement(float current, float min, float max, boolean wraps, boolean disabled) {
        if (disabled) return false;
        final float lo = normalizeMin(min, max);
        final float hi = normalizeMax(min, max);
        if (hi <= lo) return false;
        return wraps || clampValue(current, lo, hi) > lo;
    }

    /** Returns {@code true} when incrementing from {@code current} is permitted. */
    public static boolean canIncrement(float current, float min, float max, boolean wraps, boolean disabled) {
        if (disabled) return false;
        final float lo = normalizeMin(min, max);
        final float hi = normalizeMax(min, max);
        if (hi <= lo) return false;
        return wraps || clampValue(current, lo, hi) < hi;
    }

    public static float defaultWidthDp() {
        return (float) NvStepperPolicy.STEPPER_DEFAULT_WIDTH_PX;
    }

    public static float defaultHeightDp() {
        return (float) NvStepperPolicy.STEPPER_DEFAULT_HEIGHT_PX;
    }

    public static float minWidthDp() {
        return (float) NvStepperPolicy.STEPPER_MIN_WIDTH_PX;
    }

    public static float defaultCornerRadiusDp() {
        return (float) NvStepperPolicy.STEPPER_CORNER_RADIUS_PX;
    }

    public static float defaultBorderWidthDp() {
        return (float) NvStepperPolicy.STEPPER_BORDER_WIDTH_PX;
    }

    public static int surfaceRgba(boolean dark) {
        return (int) NvStepperPolicy.stepperSurfaceRgba(dark ? 1 : 0);
    }

    public static int borderRgba(boolean dark) {
        return (int) NvStepperPolicy.stepperBorderRgba(dark ? 1 : 0);
    }

    public static int dividerRgba(boolean dark) {
        return (int) NvStepperPolicy.stepperDividerRgba(dark ? 1 : 0);
    }

    public static int glyphRgba(boolean dark) {
        return (int) NvStepperPolicy.stepperGlyphRgba(dark ? 1 : 0);
    }

    public static int accentRgba(boolean dark) {
        return (int) NvStepperPolicy.stepperAccentRgba(dark ? 1 : 0);
    }

    /** Resolves intrinsic leaf content-box size for standalone {@code nv.stepper}. */
    public static boolean measureLeaf(LeafMeasure.Input in, float[] outWh) {
        if (LeafMeasure.hasVisualChildren(in.flags)) return false;
        return LeafMeasure.clampedBox(in, defaultWidthDp(), defaultHeightDp(), minWidthDp(), outWh);
    }

    /** Decodes the {@code nv.stepper} row for {@code nodeIndex}, or {@code null} if absent. */
    public static StepperModel decode(SceneReader scene, TableReader table, int nodeIndex) {
        if (scene == null || table == null || nodeIndex <= 0) return null;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return null;
        final float value = table.f32(row, NvStepperTables.Stepper.VALUE);
        final float min = table.f32(row, NvStepperTables.Stepper.MIN);
        final float max = table.f32(row, NvStepperTables.Stepper.MAX);
        final float step = table.f32(row, NvStepperTables.Stepper.STEP);
        final boolean wraps = table.bool(row, NvStepperTables.Stepper.WRAPS);
        final boolean disabled = table.bool(row, NvStepperTables.Stepper.DISABLED);
        final String label = scene.text(table, row, NvStepperTables.Stepper.LABEL);
        final boolean hasTint = table.isPresent(row, NvStepperTables.Stepper.TINT);
        final int tintRgba = hasTint ? table.color(row, NvStepperTables.Stepper.TINT) : 0;
        return new StepperModel(
                value,
                min,
                max,
                step,
                wraps,
                disabled,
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

    public float value() { return value; }
    public float min() { return min; }
    public float max() { return max; }
    public float step() { return step; }
    public boolean wraps() { return wraps; }
    public boolean disabled() { return disabled; }
    public String label() { return label; }
    public boolean hasTint() { return hasTint; }
    public int tintRgba() { return tintRgba; }
}
