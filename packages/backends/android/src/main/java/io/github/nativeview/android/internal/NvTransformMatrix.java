package io.github.nativeview.android.internal;

import android.graphics.Matrix;

import io.github.nativeview.host.Transform2D;

/**
 * What Views and Compose share of painting {@code nv.transform}: which transforms the platform's
 * translation / scale / rotation properties cannot express, the exact pixel matrix for those
 * (including enclosing stage {@code perspective_origin} in child-local coordinates), and the
 * camera distance for the others. Owner thread only; allocates nothing per call.
 */
public final class NvTransformMatrix {
    /** Unified near-eye projective divisor cutoff matching {@code packages/core/tables} {@code W_EPS}. */
    public static final float NEAR_EYE_EPS = 1e-6f;

    private final float[] affine = new float[6];
    private final float[] projective = new float[16];
    private final float[] tmp = new float[16];
    private final float[] rhs = new float[16];
    private final float[] stageMat = new float[16];
    private final float[] values = new float[9];
    private final Matrix matrix = new Matrix();

    /** True when platform view/layer properties cannot express {@code t} alone. */
    public static boolean isNeeded(Transform2D t) {
        return isNeeded(t, 0f, false, 0f, 0f, 0f, 0f);
    }

    /** {@link #isNeeded(Transform2D)} with resolved perspective distance ({@code dp}) centered at child pivot. */
    public static boolean isNeeded(Transform2D t, float effectivePerspectiveDp) {
        final boolean stage = !t.hasPerspective() && Float.isFinite(effectivePerspectiveDp) && effectivePerspectiveDp > NEAR_EYE_EPS;
        return isNeeded(t, stage ? effectivePerspectiveDp : 0f, stage, 0f, 0f, 0f, 0f);
    }

    /**
     * Full stage-aware check: returns {@code true} for skew, non-separable 2D rotate+scale,
     * {@code translate_z} under own or stage perspective, dual own+stage perspective, or any 3D op
     * under an off-center enclosing stage perspective origin.
     */
    public static boolean isNeeded(
            Transform2D t,
            float stagePerspDp,
            boolean hasStagePersp,
            float stageOxDp,
            float stageOyDp,
            float widthDp,
            float heightDp) {
        if (!t.hasTransformOps()) return false;
        final boolean validStage = hasStagePersp && Float.isFinite(stagePerspDp) && stagePerspDp > NEAR_EYE_EPS;
        final boolean skewed = Transform2D.safeSkewDeg(t.skewX) != 0f || Transform2D.safeSkewDeg(t.skewY) != 0f;
        final boolean perspTranslateZ = (t.hasPerspective() || validStage) && Math.abs(t.translateZ) > NEAR_EYE_EPS;
        final boolean dualPersp = t.hasPerspective() && validStage && t.has3D();
        final boolean offCenterStage3D = validStage && t.has3D() && (widthDp > 0f || heightDp > 0f)
                && (Math.abs(stageOxDp - t.originX * widthDp) > 1e-3f
                || Math.abs(stageOyDp - t.originY * heightDp) > 1e-3f);
        return skewed || perspTranslateZ || dualPersp || offCenterStage3D || (!t.has3D() && !t.isRotateScaleSeparable());
    }

    /**
     * Unified near-eye perspective Z scale factor {@code 1 / (1 - tz / d)}: returns {@code 1f} when
     * {@code perspectiveDp} or {@code translateZ} is inactive, and {@code 0f} when {@code w <= NEAR_EYE_EPS}.
     */
    public static float perspectiveZScale(float translateZ, float perspectiveDp) {
        if (!Float.isFinite(perspectiveDp) || perspectiveDp <= NEAR_EYE_EPS
                || !Float.isFinite(translateZ) || Math.abs(translateZ) <= NEAR_EYE_EPS) {
            return 1f;
        }
        final float w = 1f - translateZ / perspectiveDp;
        return Float.isFinite(w) && w > NEAR_EYE_EPS ? (1f / w) : 0f;
    }

    /** {@link #purePerspectiveScale(Transform2D, float, boolean)} for an effective perspective distance. */
    public static float purePerspectiveScale(Transform2D t, float effectivePerspectiveDp) {
        final boolean stage = !t.hasPerspective() && Float.isFinite(effectivePerspectiveDp) && effectivePerspectiveDp > NEAR_EYE_EPS;
        return purePerspectiveScale(t, stage ? effectivePerspectiveDp : 0f, stage);
    }

    /**
     * When {@code t} needs projection only because of {@code translate_z} under a single active
     * perspective (no 3D tilt, no skew, separable 2D scale/rotate, not dual own+stage perspective),
     * returns the exact uniform projection factor {@code 1 / (1 - tz / d)} ({@code 0f} at/behind
     * the eye; {@code Float.NaN} when a full projective or shear matrix is required).
     */
    public static float purePerspectiveScale(Transform2D t, float stagePerspDp, boolean hasStagePersp) {
        final boolean validStage = hasStagePersp && Float.isFinite(stagePerspDp) && stagePerspDp > NEAR_EYE_EPS;
        final boolean own = t.hasPerspective();
        if ((!own && !validStage) || (own && validStage) || Math.abs(t.translateZ) <= NEAR_EYE_EPS) {
            return Float.NaN;
        }
        if (Math.abs(t.rotateX) > NEAR_EYE_EPS || Math.abs(t.rotateY) > NEAR_EYE_EPS
                || Transform2D.safeSkewDeg(t.skewX) != 0f || Transform2D.safeSkewDeg(t.skewY) != 0f
                || !t.isRotateScaleSeparable()) {
            return Float.NaN;
        }
        return perspectiveZScale(t.translateZ, validStage ? stagePerspDp : t.perspective);
    }

    /**
     * Camera distance in the unit both toolkits multiply by {@code densityDpi}: the platform places
     * the eye {@code 72 px} per inch away. {@code 0}: keep the platform's default.
     */
    public static float cameraDistance(Transform2D t, float perspectiveDp, float density) {
        if (Float.isFinite(perspectiveDp) && perspectiveDp > NEAR_EYE_EPS) return perspectiveDp * density / 72f;
        // CSS without `perspective` is orthographic.
        return Math.abs(t.rotateX) > NEAR_EYE_EPS || Math.abs(t.rotateY) > NEAR_EYE_EPS ? 1e4f : 0f;
    }

    /**
     * Legacy overload resolving {@code t} with {@code perspectiveDp} centered at child's own origin.
     * Prefer {@link #resolve(Transform2D, float, boolean, float, float, float, float, float)} for stages.
     */
    public Matrix resolve(Transform2D t, float perspectiveDp, float w, float h, float density) {
        final float d = density > 0f && Float.isFinite(density) ? density : 1f;
        final boolean stage = !t.hasPerspective() && Float.isFinite(perspectiveDp) && perspectiveDp > NEAR_EYE_EPS;
        return resolve(t, stage ? perspectiveDp : 0f, stage, t.originX * (w / d), t.originY * (h / d), w, h, d);
    }

    /**
     * The exact pixel matrix that paints {@code t} on its {@code w} x {@code h} px box, optionally
     * projected through an enclosing stage perspective centered at child-local {@code (stageOxDp, stageOyDp)}.
     * Valid until the next call. Allocates nothing.
     */
    public Matrix resolve(
            Transform2D t,
            float stagePerspDp,
            boolean hasStagePersp,
            float stageOxDp,
            float stageOyDp,
            float w,
            float h,
            float density) {
        final float d = density > 0f && Float.isFinite(density) ? density : 1f;
        final float wDp = w / d, hDp = h / d;
        final boolean validStage = hasStagePersp && Float.isFinite(stagePerspDp) && stagePerspDp > NEAR_EYE_EPS;
        if (t.has3D() || validStage) {
            final float[] m = t.matrix3DWithStage(
                    wDp, hDp, validStage ? stagePerspDp : 0f, stageOxDp, stageOyDp, projective, tmp, rhs, stageMat);
            // The node is the z = 0 plane: rows and columns x, y, w remain. When perspective has no
            // tilt (m[3] == m[7] == 0), normalize by m[15] so the matrix stays affine.
            if (Math.abs(m[3]) <= 1e-9f && Math.abs(m[7]) <= 1e-9f) {
                final float w0 = m[15];
                if (!Float.isFinite(w0) || w0 <= NEAR_EYE_EPS) {
                    matrix.setScale(0f, 0f);
                    return matrix;
                }
                final float invW = 1f / w0;
                values[Matrix.MSCALE_X] = m[0] * invW;
                values[Matrix.MSKEW_X] = m[4] * invW;
                values[Matrix.MTRANS_X] = m[12] * d * invW;
                values[Matrix.MSKEW_Y] = m[1] * invW;
                values[Matrix.MSCALE_Y] = m[5] * invW;
                values[Matrix.MTRANS_Y] = m[13] * d * invW;
                values[Matrix.MPERSP_0] = 0f;
                values[Matrix.MPERSP_1] = 0f;
                values[Matrix.MPERSP_2] = 1f;
            } else {
                values[Matrix.MSCALE_X] = m[0];
                values[Matrix.MSKEW_X] = m[4];
                values[Matrix.MTRANS_X] = m[12] * d;
                values[Matrix.MSKEW_Y] = m[1];
                values[Matrix.MSCALE_Y] = m[5];
                values[Matrix.MTRANS_Y] = m[13] * d;
                values[Matrix.MPERSP_0] = m[3] / d;
                values[Matrix.MPERSP_1] = m[7] / d;
                values[Matrix.MPERSP_2] = m[15];
            }
        } else {
            final float[] m = t.matrix(0f, 0f, wDp, hDp, affine);
            values[Matrix.MSCALE_X] = m[0];
            values[Matrix.MSKEW_X] = m[2];
            values[Matrix.MTRANS_X] = m[4] * d;
            values[Matrix.MSKEW_Y] = m[1];
            values[Matrix.MSCALE_Y] = m[3];
            values[Matrix.MTRANS_Y] = m[5] * d;
            values[Matrix.MPERSP_0] = 0f;
            values[Matrix.MPERSP_1] = 0f;
            values[Matrix.MPERSP_2] = 1f;
        }
        matrix.setValues(values);
        return matrix;
    }

    /**
     * Unprojects screen-space {@code (px, py)} through {@code inverse} into {@code outXY[0..2]},
     * rejecting non-finite coordinates and projective points behind the eye
     * ({@code w_fwd = MPERSP_0 * lx + MPERSP_1 * ly + MPERSP_2 <= NEAR_EYE_EPS}, matching
     * {@code packages/core/tables/src/transform/mat4.rs}). Allocates nothing.
     */
    public static boolean unprojectPoint(
            float[] forwardValues, Matrix inverse, float px, float py, float[] outXY) {
        outXY[0] = px;
        outXY[1] = py;
        inverse.mapPoints(outXY);
        final float lx = outXY[0], ly = outXY[1];
        if (!Float.isFinite(lx) || !Float.isFinite(ly)) return false;
        final float wFwd = forwardValues[Matrix.MPERSP_0] * lx
                + forwardValues[Matrix.MPERSP_1] * ly
                + forwardValues[Matrix.MPERSP_2];
        return Float.isFinite(wFwd) && wFwd > NEAR_EYE_EPS;
    }
}
