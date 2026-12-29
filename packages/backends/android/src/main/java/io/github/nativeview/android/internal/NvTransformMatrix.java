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
    public static final float NEAR_EYE_EPS = Transform2D.NEAR_EYE_EPS;

    private final float[] affine = new float[6];
    private final float[] projective = new float[16];
    private final float[] tmp = new float[16];
    private final float[] rhs = new float[16];
    private final float[] stageMat = new float[16];
    private final float[] values = new float[9];
    private final Matrix matrix = new Matrix();

    public static boolean isNeeded(Transform2D t) { return t.isCanvasMatrixNeeded(0f, false, 0f, 0f, 0f, 0f); }
    public static boolean isNeeded(Transform2D t, float effectivePerspectiveDp) { return t.isCanvasMatrixNeeded(effectivePerspectiveDp); }
    public static boolean isNeeded(Transform2D t, float stagePerspDp, boolean hasStagePersp, float stageOxDp, float stageOyDp, float widthDp, float heightDp) {
        return t.isCanvasMatrixNeeded(stagePerspDp, hasStagePersp, stageOxDp, stageOyDp, widthDp, heightDp);
    }
    public static float perspectiveZScale(float translateZ, float perspectiveDp) { return Transform2D.perspectiveZScale(translateZ, perspectiveDp); }
    public static float purePerspectiveScale(Transform2D t, float effectivePerspectiveDp) { return t.purePerspectiveScale(effectivePerspectiveDp); }
    public static float purePerspectiveScale(Transform2D t, float stagePerspDp, boolean hasStagePersp) { return t.purePerspectiveScale(stagePerspDp, hasStagePersp); }
    public static float cameraDistance(Transform2D t, float perspectiveDp, float density) { return t.cameraDistance(perspectiveDp, density); }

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
                return setMatrix(m[0] * invW, m[4] * invW, m[12] * d * invW, m[1] * invW, m[5] * invW, m[13] * d * invW, 0f, 0f, 1f);
            }
            return setMatrix(m[0], m[4], m[12] * d, m[1], m[5], m[13] * d, m[3] / d, m[7] / d, m[15]);
        }
        final float[] m = t.matrix(0f, 0f, wDp, hDp, affine);
        return setMatrix(m[0], m[2], m[4] * d, m[1], m[3], m[5] * d, 0f, 0f, 1f);
    }

    private Matrix setMatrix(float sx, float kx, float tx, float ky, float sy, float ty, float p0, float p1, float p2) {
        values[Matrix.MSCALE_X] = sx; values[Matrix.MSKEW_X] = kx; values[Matrix.MTRANS_X] = tx;
        values[Matrix.MSKEW_Y] = ky; values[Matrix.MSCALE_Y] = sy; values[Matrix.MTRANS_Y] = ty;
        values[Matrix.MPERSP_0] = p0; values[Matrix.MPERSP_1] = p1; values[Matrix.MPERSP_2] = p2;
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
