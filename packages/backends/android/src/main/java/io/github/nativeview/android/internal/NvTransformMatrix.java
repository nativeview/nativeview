package io.github.nativeview.android.internal;

import android.graphics.Matrix;

import io.github.nativeview.host.Transform2D;

/**
 * What Views and Compose share of painting {@code nv.transform}: which transforms the platform's
 * translation / scale / rotation properties cannot express, the exact pixel matrix for those, and the
 * camera distance for the others. Owner thread only.
 */
public final class NvTransformMatrix {
    private final float[] affine = new float[6];
    private final float[] projective = new float[16];
    private final float[] values = new float[9];
    private final Matrix matrix = new Matrix();

    /** True for a skew, or for a 2D rotation under a non-uniform scale: the platform has no property for a shear. */
    public static boolean isNeeded(Transform2D t) {
        if (!t.hasTransformOps()) return false;
        final boolean skewed = Transform2D.safeSkewDeg(t.skewX) != 0f || Transform2D.safeSkewDeg(t.skewY) != 0f;
        return skewed || (!t.has3D() && !t.isRotateScaleSeparable());
    }

    /**
     * Camera distance in the unit both toolkits multiply by {@code densityDpi}: the platform places
     * the eye {@code 72 px} per inch away. {@code 0}: keep the platform's default.
     */
    public static float cameraDistance(Transform2D t, float perspectiveDp, float density) {
        if (Float.isFinite(perspectiveDp) && perspectiveDp > 1e-6f) return perspectiveDp * density / 72f;
        // CSS without `perspective` is orthographic.
        return Math.abs(t.rotateX) > 1e-6f || Math.abs(t.rotateY) > 1e-6f ? 1e4f : 0f;
    }

    /**
     * The matrix that paints {@code t} on its {@code w} x {@code h} px box, seen from
     * {@code perspectiveDp} (the node's own or its stage's). Valid until the next call.
     */
    public Matrix resolve(Transform2D t, float perspectiveDp, float w, float h, float density) {
        if (t.has3D()) {
            final float[] m = t.matrix3D(0f, 0f, w / density, h / density, perspectiveDp, projective);
            // The node is the z = 0 plane: rows and columns x, y, w remain.
            values[Matrix.MSCALE_X] = m[0];
            values[Matrix.MSKEW_X] = m[4];
            values[Matrix.MTRANS_X] = m[12] * density;
            values[Matrix.MSKEW_Y] = m[1];
            values[Matrix.MSCALE_Y] = m[5];
            values[Matrix.MTRANS_Y] = m[13] * density;
            values[Matrix.MPERSP_0] = m[3] / density;
            values[Matrix.MPERSP_1] = m[7] / density;
            values[Matrix.MPERSP_2] = m[15];
        } else {
            final float[] m = t.matrix(0f, 0f, w / density, h / density, affine);
            values[Matrix.MSCALE_X] = m[0];
            values[Matrix.MSKEW_X] = m[2];
            values[Matrix.MTRANS_X] = m[4] * density;
            values[Matrix.MSKEW_Y] = m[1];
            values[Matrix.MSCALE_Y] = m[3];
            values[Matrix.MTRANS_Y] = m[5] * density;
            values[Matrix.MPERSP_0] = 0f;
            values[Matrix.MPERSP_1] = 0f;
            values[Matrix.MPERSP_2] = 1f;
        }
        matrix.setValues(values);
        return matrix;
    }
}
