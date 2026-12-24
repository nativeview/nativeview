package io.github.nativeview.android.internal;

import android.graphics.Matrix;
import android.os.Build;
import android.view.View;

import io.github.nativeview.host.Transform2D;

/**
 * Paints a node's {@code nv.transform} (2D and 3D) on its {@link View}: translation/scale/rotation
 * about {@code (originX * width, originY * height)}, {@code rotationX/Y}, {@code translationZ},
 * {@code cameraDistance}, and {@code backface-visibility: hidden} culling. Main thread only;
 * allocates nothing per frame.
 */
public final class NvViewTransform {
    private NvViewTransform() {}

    private static final float[] SCRATCH = new float[6];
    private static final float[] MAT16 = new float[16];
    private static final float[] VALUES = new float[9];
    private static final Matrix MATRIX = new Matrix();

    /** Applies {@code t} to {@code view} for its {@code wPx} x {@code hPx} box. */
    public static void apply(View view, Transform2D t, int wPx, int hPx, float rawDensity) {
        apply(view, t, wPx, hPx, rawDensity, t.perspective, false, null);
    }

    /**
     * Applies {@code t} with resolved {@code effectivePerspectiveDp} (own or inherited stage
     * perspective) and {@code backfaceCulled} state.
     */
    public static void apply(
            View view,
            Transform2D t,
            int wPx,
            int hPx,
            float rawDensity,
            float effectivePerspectiveDp,
            boolean backfaceCulled,
            NvViewNode node) {
        final float density = rawDensity > 0f && Float.isFinite(rawDensity) ? rawDensity : 1f;
        if (view instanceof NvBoxViews.BoxFrameLayout) {
            ((NvBoxViews.BoxFrameLayout) view).setBackfaceCulled(backfaceCulled);
        }
        if (node != null) {
            if (backfaceCulled) {
                node.backfaceCulled = true;
                if (view.getVisibility() == View.VISIBLE) view.setVisibility(View.INVISIBLE);
            } else if (node.backfaceCulled) {
                node.backfaceCulled = false;
                if (view.getVisibility() == View.INVISIBLE) view.setVisibility(View.VISIBLE);
            }
        }
        final boolean identity = !t.hasTransformOps();
        final boolean hasSkew = Math.abs(Transform2D.safeSkewDeg(t.skewX)) > 1e-6f
                || Math.abs(Transform2D.safeSkewDeg(t.skewY)) > 1e-6f;
        final boolean viaMatrix = !identity && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q
                && ((!t.has3D() && !t.isRotateScaleSeparable()) || (t.has3D() && hasSkew));
        if (viaMatrix) {
            clearProperties(view, density);
            if (t.has3D()) {
                t.matrix3D(0f, 0f, wPx / density, hPx / density, MAT16);
                VALUES[0] = MAT16[0];  VALUES[1] = MAT16[4];  VALUES[2] = MAT16[12] * density;
                VALUES[3] = MAT16[1];  VALUES[4] = MAT16[5];  VALUES[5] = MAT16[13] * density;
                VALUES[6] = MAT16[3] / density; VALUES[7] = MAT16[7] / density; VALUES[8] = MAT16[15];
            } else {
                t.matrix(0f, 0f, wPx / density, hPx / density, SCRATCH);
                VALUES[0] = SCRATCH[0]; VALUES[1] = SCRATCH[2]; VALUES[2] = SCRATCH[4] * density;
                VALUES[3] = SCRATCH[1]; VALUES[4] = SCRATCH[3]; VALUES[5] = SCRATCH[5] * density;
                VALUES[6] = 0f; VALUES[7] = 0f; VALUES[8] = 1f;
            }
            MATRIX.setValues(VALUES);
            view.setAnimationMatrix(MATRIX);
            return;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && view.getAnimationMatrix() != null) view.setAnimationMatrix(null);
        if (identity) {
            clearProperties(view, density);
            return;
        }
        view.setPivotX(t.originX * wPx);
        view.setPivotY(t.originY * hPx);
        // `View.setCameraDistance(d)` divides `d` by `densityDpi` when forwarding to `RenderNode`,
        // where `Sk3DView` multiplies by 72 px/inch -> effective eye Z = d * (72 / densityDpi).
        // Match CSS `perspective: P dp` (`P * density` px) via `d = (P * density / 72) * densityDpi`.
        final float dpi = view.getResources() != null && view.getResources().getDisplayMetrics() != null
                && view.getResources().getDisplayMetrics().densityDpi > 0
                ? view.getResources().getDisplayMetrics().densityDpi
                : (160f * density);
        final float persp = Float.isFinite(effectivePerspectiveDp) && effectivePerspectiveDp > 1e-6f
                ? Math.max(1f, (effectivePerspectiveDp * density / 72f) * dpi)
                : ((Math.abs(t.rotateX) > 1e-6f || Math.abs(t.rotateY) > 1e-6f) ? 1e4f * dpi : 1280f * density);
        if (view.getCameraDistance() != persp) view.setCameraDistance(persp);
        setProperties(view, t.translateX * density, t.translateY * density, t.translateZ * density,
                t.scaleX, t.scaleY, t.rotateDeg, t.rotateX, t.rotateY);
    }

    private static void clearProperties(View v, float density) {
        setProperties(v, 0f, 0f, 0f, 1f, 1f, 0f, 0f, 0f);
        final float defCam = 1280f * density;
        if (v.getCameraDistance() != defCam) v.setCameraDistance(defCam);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P && v.isPivotSet()) v.resetPivot();
    }

    private static void setProperties(
            View v, float tx, float ty, float tz, float sx, float sy, float rz, float rx, float ry) {
        if (v.getTranslationX() != tx) v.setTranslationX(tx);
        if (v.getTranslationY() != ty) v.setTranslationY(ty);
        if (v.getTranslationZ() != tz) v.setTranslationZ(tz);
        if (v.getScaleX() != sx) v.setScaleX(sx);
        if (v.getScaleY() != sy) v.setScaleY(sy);
        if (v.getRotation() != rz) v.setRotation(rz);
        if (v.getRotationX() != rx) v.setRotationX(rx);
        if (v.getRotationY() != ry) v.setRotationY(ry);
    }
}
