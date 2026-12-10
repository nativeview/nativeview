package io.github.nativeview.android.internal;

import android.graphics.Matrix;
import android.os.Build;
import android.view.View;

import io.github.nativeview.host.Transform2D;

/**
 * Paints a node's {@code nv.transform} on its {@link View}: the reference matrix
 * ({@link Transform2D#matrix}) about {@code (originX * width, originY * height)}, with dp
 * translations scaled by the display density. View properties ({@code translation},
 * {@code scale}, {@code rotation} about {@code pivot}) express {@code T * R * S}; the reference is
 * {@code T * S * R}, which differs only for a non-uniform scale with a rotation (a shear), painted
 * through the render node's animation matrix (API 29+) instead. Main thread only; allocates
 * nothing per frame.
 */
public final class NvViewTransform {
    private NvViewTransform() {}

    private static final float[] SCRATCH = new float[6];
    private static final float[] VALUES = new float[9];
    private static final Matrix MATRIX = new Matrix();

    /** Applies {@code t} to {@code view} for its {@code wPx} x {@code hPx} box. */
    public static void apply(View view, Transform2D t, int wPx, int hPx, float rawDensity) {
        final float density = rawDensity > 0f && Float.isFinite(rawDensity) ? rawDensity : 1f;
        final boolean identity = t.isIdentity();
        final boolean viaMatrix = !identity && !t.isRotateScaleSeparable() && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q;
        if (viaMatrix) {
            clearProperties(view);
            t.matrix(0f, 0f, wPx / density, hPx / density, SCRATCH);
            VALUES[0] = SCRATCH[0]; VALUES[1] = SCRATCH[2]; VALUES[2] = SCRATCH[4] * density;
            VALUES[3] = SCRATCH[1]; VALUES[4] = SCRATCH[3]; VALUES[5] = SCRATCH[5] * density;
            VALUES[6] = 0f; VALUES[7] = 0f; VALUES[8] = 1f;
            MATRIX.setValues(VALUES);
            view.setAnimationMatrix(MATRIX);
            return;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && view.getAnimationMatrix() != null) view.setAnimationMatrix(null);
        if (identity) {
            clearProperties(view);
            return;
        }
        // Always set: until a pivot is set explicitly, a View pivots about its center although
        // `getPivotX()` reads 0 (so a top-left origin would compare equal and never apply).
        view.setPivotX(t.originX * wPx);
        view.setPivotY(t.originY * hPx);
        // Below API 29 a sheared (non-uniform scale + rotation) box paints its closest T * R * S.
        setProperties(view, t.translateX * density, t.translateY * density, t.scaleX, t.scaleY, t.rotateDeg);
    }

    /**
     * Identity properties; an untransformed view keeps (or regains, API 28+) the default center
     * pivot so platform animations on it are unaffected by an earlier {@code nv.transform}.
     */
    private static void clearProperties(View v) {
        setProperties(v, 0f, 0f, 1f, 1f, 0f);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P && v.isPivotSet()) v.resetPivot();
    }

    private static void setProperties(View v, float tx, float ty, float sx, float sy, float deg) {
        if (v.getTranslationX() != tx) v.setTranslationX(tx);
        if (v.getTranslationY() != ty) v.setTranslationY(ty);
        if (v.getScaleX() != sx) v.setScaleX(sx);
        if (v.getScaleY() != sy) v.setScaleY(sy);
        if (v.getRotation() != deg) v.setRotation(deg);
    }
}
