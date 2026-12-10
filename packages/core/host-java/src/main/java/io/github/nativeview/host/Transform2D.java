package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvTables;

/**
 * One node's sealed {@code nv.transform} row and its 2D affine paint matrix, mirroring
 * {@code Transform2D::to_surface_matrix_2d} ({@code packages/core/tables/src/transform.rs}) and
 * {@code nv/host/transform.hpp} exactly:
 *
 * <pre>M = T(origin) * T(translate) * S(scale) * R(rotate_deg) * T(-origin)</pre>
 *
 * in the node's box coordinates ({@code 0..width}, {@code 0..height}, Y down, clockwise degrees),
 * with {@code origin = (originX * width, originY * height)}. Mutable and reused across frames, so
 * reading a node's transform allocates nothing.
 */
public final class Transform2D {
    public float translateX, translateY, scaleX = 1f, scaleY = 1f, rotateDeg, originX = 0.5f, originY = 0.5f;

    /** Resets to identity (a node without a row). */
    public Transform2D clear() {
        translateX = 0f; translateY = 0f; scaleX = 1f; scaleY = 1f; rotateDeg = 0f; originX = 0.5f; originY = 0.5f;
        return this;
    }

    /** Sets every channel, sealing non-finite values to identity and clamping the origin to {@code 0..1}. */
    public Transform2D set(float tx, float ty, float sx, float sy, float deg, float ox, float oy) {
        translateX = fin(tx, 0f); translateY = fin(ty, 0f);
        scaleX = fin(sx, 1f); scaleY = fin(sy, 1f);
        rotateDeg = fin(deg, 0f);
        originX = Math.max(0f, Math.min(1f, fin(ox, 0.5f)));
        originY = Math.max(0f, Math.min(1f, fin(oy, 0.5f)));
        return this;
    }

    /** Reads node {@code index}'s row of the published {@code nv.transform} table (identity without one). */
    public Transform2D read(SceneReader s, TableReader table, int index) {
        final int r = s.rowOf(table, index);
        if (r < 0) return clear();
        return set(table.f32Or(r, NvTables.Transform.TRANSLATE_X, 0f), table.f32Or(r, NvTables.Transform.TRANSLATE_Y, 0f),
                table.f32Or(r, NvTables.Transform.SCALE_X, 1f), table.f32Or(r, NvTables.Transform.SCALE_Y, 1f),
                table.f32Or(r, NvTables.Transform.ROTATE_DEG, 0f),
                table.f32Or(r, NvTables.Transform.ORIGIN_X, 0.5f), table.f32Or(r, NvTables.Transform.ORIGIN_Y, 0.5f));
    }

    /** Maps every point to itself (the origin is irrelevant), within the reference's {@code 1e-6}. */
    public boolean isIdentity() {
        return Math.abs(translateX) <= 1e-6f && Math.abs(translateY) <= 1e-6f && Math.abs(scaleX - 1f) <= 1e-6f
                && Math.abs(scaleY - 1f) <= 1e-6f && Math.abs(rotateDeg) <= 1e-6f;
    }

    /**
     * True when the matrix is {@code T * R * S} about one pivot (what Android {@code View} /
     * Compose {@code graphicsLayer} properties express): no rotation, or a uniform scale.
     * {@code S * R} with a non-uniform scale and a rotation shears the box.
     */
    public boolean isRotateScaleSeparable() {
        return Math.abs(rotateDeg) <= 1e-6f || scaleX == scaleY;
    }

    /**
     * Writes {@code [a, b, c, d, tx, ty]} ({@code x' = a*x + c*y + tx}, {@code y' = b*x + d*y + ty})
     * for a {@code width} x {@code height} box at {@code (x, y)} into {@code out[0..6]}.
     */
    public float[] matrix(float x, float y, float width, float height, float[] out) {
        if (isIdentity()) {
            out[0] = 1f; out[1] = 0f; out[2] = 0f; out[3] = 1f; out[4] = 0f; out[5] = 0f;
            return out;
        }
        float sin = 0f, cos = 1f;
        if (Math.abs(rotateDeg) > 1e-6f) {
            final double rad = Math.toRadians(rotateDeg);
            sin = (float) Math.sin(rad);
            cos = (float) Math.cos(rad);
        }
        final float w = Float.isFinite(width) ? Math.max(width, 0f) : 0f, h = Float.isFinite(height) ? Math.max(height, 0f) : 0f;
        final float a = scaleX * cos, b = scaleY * sin, c = -scaleX * sin, d = scaleY * cos;
        final float ox = fin(x, 0f) + originX * w, oy = fin(y, 0f) + originY * h;
        out[0] = a; out[1] = b; out[2] = c; out[3] = d;
        out[4] = ox + translateX - (a * ox + c * oy);
        out[5] = oy + translateY - (b * ox + d * oy);
        return out;
    }

    private static float fin(float v, float fallback) { return Float.isFinite(v) ? v : fallback; }
}
