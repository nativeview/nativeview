package io.github.nativeview.android.internal;

import android.os.Build;
import android.view.View;

import io.github.nativeview.host.Transform2D;

/**
 * Paints a node's {@code nv.transform} (2D and 3D) on its {@link View}: translation/scale/rotation
 * about {@code (originX * width, originY * height)}, {@code rotationX/Y},
 * {@code cameraDistance}, and {@code backface-visibility: hidden} culling. Main thread only;
 * allocates nothing per frame.
 */
public final class NvViewTransform {
    private NvViewTransform() {}

    private static final NvTransformMatrix MATRIX = new NvTransformMatrix();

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
        // Below API 29 a view takes no matrix: a shear shows without its skew there.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && NvTransformMatrix.isNeeded(t)) {
            clearProperties(view, density);
            view.setAnimationMatrix(MATRIX.resolve(t, effectivePerspectiveDp, wPx, hPx, density));
            return;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && view.getAnimationMatrix() != null) view.setAnimationMatrix(null);
        if (identity) {
            clearProperties(view, density);
            return;
        }
        view.setPivotX(t.originX * wPx);
        view.setPivotY(t.originY * hPx);
        final float distance = NvTransformMatrix.cameraDistance(t, effectivePerspectiveDp, density);
        final int densityDpi = view.getResources().getDisplayMetrics().densityDpi;
        final float persp = distance > 0f
                ? Math.max(1f, distance * (densityDpi > 0 ? densityDpi : 160f * density))
                : 1280f * density;
        if (view.getCameraDistance() != persp) view.setCameraDistance(persp);
        setProperties(view, t.translateX * density, t.translateY * density,
                t.scaleX, t.scaleY, t.rotateDeg, t.rotateX, t.rotateY);
    }

    private static void clearProperties(View v, float density) {
        setProperties(v, 0f, 0f, 1f, 1f, 0f, 0f, 0f);
        final float defCam = 1280f * density;
        if (v.getCameraDistance() != defCam) v.setCameraDistance(defCam);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P && v.isPivotSet()) v.resetPivot();
    }

    private static void setProperties(
            View v, float tx, float ty, float sx, float sy, float rz, float rx, float ry) {
        if (v.getTranslationX() != tx) v.setTranslationX(tx);
        if (v.getTranslationY() != ty) v.setTranslationY(ty);
        if (v.getScaleX() != sx) v.setScaleX(sx);
        if (v.getScaleY() != sy) v.setScaleY(sy);
        if (v.getRotation() != rz) v.setRotation(rz);
        if (v.getRotationX() != rx) v.setRotationX(rx);
        if (v.getRotationY() != ry) v.setRotationY(ry);
    }
}
