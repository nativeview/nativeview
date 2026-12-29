package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvTables;

/**
 * One node's sealed {@code nv.transform} row and its 2D affine / 4x4 projective 3D paint matrices,
 * mirroring {@code Transform2D} and {@code Mat4} ({@code packages/core/tables/src/transform.rs})
 * and {@code nv/host/transform.hpp} exactly:
 *
 * <pre>M = T(origin) * P_self * T(tx, ty, tz) * S(sx, sy, 1) * Rz(deg) * Rx(rx) * Ry(ry) * T(-origin)</pre>
 *
 * Mutable and reused across frames, so reading a node's transform allocates nothing.
 */
public final class Transform2D {
    private static final float EPS = 1e-6f;

    public float translateX, translateY, scaleX = 1f, scaleY = 1f, rotateDeg, originX = 0.5f, originY = 0.5f;
    public float rotateX, rotateY, translateZ, perspective, perspectiveOriginX = 0.5f, perspectiveOriginY = 0.5f;
    public int transformStyle = NvTables.Values.TransformStyle.FLAT;
    public int backfaceVisibility = NvTables.Values.BackfaceVisibility.VISIBLE;
    public float skewX, skewY;

    /** Reduces {@code deg} modulo 180 into (-90, 90] and clamps to [-89.9, 89.9]. */
    public static float safeSkewDeg(float deg) {
        if (!Float.isFinite(deg) || Math.abs(deg) <= EPS) return 0f;
        float r = deg % 180f;
        if (r > 90f) r -= 180f;
        else if (r < -90f) r += 180f;
        final float c = Math.max(-89.9f, Math.min(89.9f, r));
        return Math.abs(c) <= EPS ? 0f : c;
    }

    /** Evaluates {@code tan(safeSkewDeg(deg))} in radians, guaranteed finite. */
    public static float safeSkewTan(float deg) {
        final float d = safeSkewDeg(deg);
        return d == 0f ? 0f : (float) Math.tan(Math.toRadians(d));
    }

    /** Resets to identity (a node without a row). */
    public Transform2D clear() {
        translateX = 0f; translateY = 0f; scaleX = 1f; scaleY = 1f; rotateDeg = 0f; originX = 0.5f; originY = 0.5f;
        rotateX = 0f; rotateY = 0f; translateZ = 0f; perspective = 0f;
        perspectiveOriginX = 0.5f; perspectiveOriginY = 0.5f;
        transformStyle = NvTables.Values.TransformStyle.FLAT;
        backfaceVisibility = NvTables.Values.BackfaceVisibility.VISIBLE;
        skewX = 0f; skewY = 0f;
        return this;
    }

    /** Sets 2D channels (resets 3D channels to identity), sealing non-finite values and clamping origins to {@code 0..1}. */
    public Transform2D set(float tx, float ty, float sx, float sy, float deg, float ox, float oy) {
        return set3D(tx, ty, sx, sy, deg, ox, oy, 0f, 0f, 0f, 0f, 0.5f, 0.5f,
                NvTables.Values.TransformStyle.FLAT, NvTables.Values.BackfaceVisibility.VISIBLE, 0f, 0f);
    }

    /** Sets 2D and 3D channels (zero skew), sealing non-finite values and clamping origins to {@code 0..1}. */
    public Transform2D set3D(
            float tx, float ty, float sx, float sy, float deg, float ox, float oy,
            float rx, float ry, float tz, float persp, float pox, float poy,
            int style, int backface) {
        return set3D(tx, ty, sx, sy, deg, ox, oy, rx, ry, tz, persp, pox, poy, style, backface, 0f, 0f);
    }

    /** Sets all 2D, 3D, and skew channels, sealing non-finite values and clamping origins to {@code 0..1}. */
    public Transform2D set3D(
            float tx, float ty, float sx, float sy, float deg, float ox, float oy,
            float rx, float ry, float tz, float persp, float pox, float poy,
            int style, int backface, float kx, float ky) {
        translateX = fin(tx, 0f); translateY = fin(ty, 0f);
        scaleX = fin(sx, 1f); scaleY = fin(sy, 1f);
        rotateDeg = fin(deg, 0f);
        originX = clamp01(fin(ox, 0.5f));
        originY = clamp01(fin(oy, 0.5f));
        rotateX = fin(rx, 0f); rotateY = fin(ry, 0f);
        translateZ = fin(tz, 0f);
        final float p = fin(persp, 0f);
        perspective = p > EPS ? p : 0f;
        perspectiveOriginX = clamp01(fin(pox, 0.5f));
        perspectiveOriginY = clamp01(fin(poy, 0.5f));
        transformStyle = style == NvTables.Values.TransformStyle.PRESERVE3D
                ? NvTables.Values.TransformStyle.PRESERVE3D : NvTables.Values.TransformStyle.FLAT;
        backfaceVisibility = backface == NvTables.Values.BackfaceVisibility.HIDDEN
                ? NvTables.Values.BackfaceVisibility.HIDDEN : NvTables.Values.BackfaceVisibility.VISIBLE;
        skewX = fin(kx, 0f);
        skewY = fin(ky, 0f);
        return this;
    }

    /** Reads node {@code index}'s row of the published {@code nv.transform} table (identity without one). */
    public Transform2D read(SceneReader s, TableReader table, int index) {
        final int r = s.rowOf(table, index);
        if (r < 0) return clear();
        return set3D(
                table.f32Or(r, NvTables.Transform.TRANSLATE_X, 0f), table.f32Or(r, NvTables.Transform.TRANSLATE_Y, 0f),
                table.f32Or(r, NvTables.Transform.SCALE_X, 1f), table.f32Or(r, NvTables.Transform.SCALE_Y, 1f),
                table.f32Or(r, NvTables.Transform.ROTATE_DEG, 0f),
                table.f32Or(r, NvTables.Transform.ORIGIN_X, 0.5f), table.f32Or(r, NvTables.Transform.ORIGIN_Y, 0.5f),
                table.f32Or(r, NvTables.Transform.ROTATE_X, 0f), table.f32Or(r, NvTables.Transform.ROTATE_Y, 0f),
                table.f32Or(r, NvTables.Transform.TRANSLATE_Z, 0f), table.f32Or(r, NvTables.Transform.PERSPECTIVE, 0f),
                table.f32Or(r, NvTables.Transform.PERSPECTIVE_ORIGIN_X, 0.5f),
                table.f32Or(r, NvTables.Transform.PERSPECTIVE_ORIGIN_Y, 0.5f),
                table.u32(r, NvTables.Transform.TRANSFORM_STYLE),
                table.u32(r, NvTables.Transform.BACKFACE_VISIBILITY),
                table.f32Or(r, NvTables.Transform.SKEW_X, 0f),
                table.f32Or(r, NvTables.Transform.SKEW_Y, 0f));
    }

    public boolean hasPerspective() { return Float.isFinite(perspective) && perspective > EPS; }
    public boolean isPreserve3D() { return transformStyle == NvTables.Values.TransformStyle.PRESERVE3D; }
    public boolean isBackfaceHidden() { return backfaceVisibility == NvTables.Values.BackfaceVisibility.HIDDEN; }

    public boolean hasTransformOps() {
        return Math.abs(translateX) > EPS || Math.abs(translateY) > EPS || Math.abs(translateZ) > EPS
                || Math.abs(scaleX - 1f) > EPS || Math.abs(scaleY - 1f) > EPS
                || Math.abs(rotateDeg) > EPS || Math.abs(rotateX) > EPS || Math.abs(rotateY) > EPS
                || Math.abs(safeSkewDeg(skewX)) > EPS || Math.abs(safeSkewDeg(skewY)) > EPS;
    }

    public boolean has3D() {
        return Math.abs(rotateX) > EPS || Math.abs(rotateY) > EPS || Math.abs(translateZ) > EPS
                || hasPerspective() || isPreserve3D() || isBackfaceHidden();
    }

    /** Complete no-op ({@code Flat}, {@code Visible}, no ops, no perspective), within {@code 1e-6}. */
    public boolean isIdentity() {
        return !hasTransformOps() && !hasPerspective() && !isPreserve3D() && !isBackfaceHidden();
    }

    /** True when the 2D matrix is {@code T * R * S} about one pivot (no shear / skew) and no 3D skew conflicts. */
    public boolean isRotateScaleSeparable() {
        if (Math.abs(safeSkewDeg(skewX)) > EPS || Math.abs(safeSkewDeg(skewY)) > EPS) return false;
        return (Math.abs(rotateDeg) <= EPS && Math.abs(rotateX) <= EPS && Math.abs(rotateY) <= EPS)
                || scaleX == scaleY;
    }

    /**
     * Writes {@code [a, b, c, d, tx, ty]} for a {@code width} x {@code height} box at {@code (x, y)}
     * into {@code out[0..6]}.
     */
    public float[] matrix(float x, float y, float width, float height, float[] out) {
        final float kx = safeSkewTan(skewX), ky = safeSkewTan(skewY);
        if (Math.abs(translateX) <= EPS && Math.abs(translateY) <= EPS && Math.abs(scaleX - 1f) <= EPS
                && Math.abs(scaleY - 1f) <= EPS && Math.abs(rotateDeg) <= EPS && kx == 0f && ky == 0f) {
            out[0] = 1f; out[1] = 0f; out[2] = 0f; out[3] = 1f; out[4] = 0f; out[5] = 0f;
            return out;
        }
        float sin = 0f, cos = 1f;
        if (Math.abs(rotateDeg) > EPS) {
            final double rad = Math.toRadians(rotateDeg);
            sin = (float) Math.sin(rad);
            cos = (float) Math.cos(rad);
        }
        final float w = Float.isFinite(width) ? Math.max(width, 0f) : 0f, h = Float.isFinite(height) ? Math.max(height, 0f) : 0f;
        final float a0 = scaleX * cos, b0 = scaleY * sin, c0 = -scaleX * sin, d0 = scaleY * cos;
        final float s00 = 1f + kx * ky;
        final float a = a0 * s00 + c0 * ky, b = b0 * s00 + d0 * ky, c = a0 * kx + c0, d = b0 * kx + d0;
        final float ox = fin(x, 0f) + originX * w, oy = fin(y, 0f) + originY * h;
        out[0] = a; out[1] = b; out[2] = c; out[3] = d;
        out[4] = ox + translateX - (a * ox + c * oy);
        out[5] = oy + translateY - (b * ox + d * oy);
        return out;
    }

    /** Writes column-major 4x4 projective surface matrix into {@code out[0..16]}. */
    public float[] matrix3D(float x, float y, float width, float height, float[] out) {
        return matrix3D(x, y, width, height, perspective, out);
    }

    /** {@link #matrix3D} seen from {@code eyeDp}: {@link #effectivePerspective} where a stage gives the perspective. */
    public float[] matrix3D(float x, float y, float width, float height, float eyeDp, float[] out) {
        return matrix3D(x, y, width, height, eyeDp, out, new float[16], new float[16]);
    }

    /** Zero-allocation {@link #matrix3D} using caller-owned 16-float scratch buffers {@code tmp} and {@code rhs}. */
    public float[] matrix3D(
            float x, float y, float width, float height, float eyeDp, float[] out, float[] tmp, float[] rhs) {
        mat4Identity(out);
        if (!hasTransformOps()) return out;
        final float w = Float.isFinite(width) ? Math.max(width, 0f) : 0f;
        final float h = Float.isFinite(height) ? Math.max(height, 0f) : 0f;
        final float ox = fin(x, 0f) + originX * w, oy = fin(y, 0f) + originY * h;
        mat4Translate(out, ox, oy, 0f);
        if (eyeDp > EPS) { mat4Perspective(rhs, eyeDp); mat4Mul(out, rhs, tmp); System.arraycopy(tmp, 0, out, 0, 16); }
        if (Math.abs(translateX) > EPS || Math.abs(translateY) > EPS || Math.abs(translateZ) > EPS) {
            mat4Translate(rhs, translateX, translateY, translateZ); mat4Mul(out, rhs, tmp); System.arraycopy(tmp, 0, out, 0, 16);
        }
        if (Math.abs(scaleX - 1f) > EPS || Math.abs(scaleY - 1f) > EPS) {
            mat4Scale(rhs, scaleX, scaleY, 1f); mat4Mul(out, rhs, tmp); System.arraycopy(tmp, 0, out, 0, 16);
        }
        if (Math.abs(rotateDeg) > EPS) { mat4RotateZ(rhs, rotateDeg); mat4Mul(out, rhs, tmp); System.arraycopy(tmp, 0, out, 0, 16); }
        if (Math.abs(rotateX) > EPS) { mat4RotateX(rhs, rotateX); mat4Mul(out, rhs, tmp); System.arraycopy(tmp, 0, out, 0, 16); }
        if (Math.abs(rotateY) > EPS) { mat4RotateY(rhs, rotateY); mat4Mul(out, rhs, tmp); System.arraycopy(tmp, 0, out, 0, 16); }
        if (Math.abs(safeSkewDeg(skewX)) > EPS) { mat4SkewX(rhs, skewX); mat4Mul(out, rhs, tmp); System.arraycopy(tmp, 0, out, 0, 16); }
        if (Math.abs(safeSkewDeg(skewY)) > EPS) { mat4SkewY(rhs, skewY); mat4Mul(out, rhs, tmp); System.arraycopy(tmp, 0, out, 0, 16); }
        mat4Translate(rhs, -ox, -oy, 0f); mat4Mul(out, rhs, tmp); System.arraycopy(tmp, 0, out, 0, 16);
        return out;
    }

    /**
     * Zero-allocation child-local 4x4 projective matrix composed with an enclosing stage's
     * perspective ({@code stagePerspDp}) centered at child-local {@code (stageOxDp, stageOyDp)}.
     */
    public float[] matrix3DWithStage(
            float width, float height, float stagePerspDp, float stageOxDp, float stageOyDp,
            float[] out, float[] tmp, float[] rhs, float[] stageMat) {
        matrix3D(0f, 0f, width, height, perspective, out, tmp, rhs);
        if (Float.isFinite(stagePerspDp) && stagePerspDp > EPS) {
            mat4Translate(stageMat, fin(stageOxDp, 0f), fin(stageOyDp, 0f), 0f);
            mat4Perspective(rhs, stagePerspDp);
            mat4Mul(stageMat, rhs, tmp);
            mat4Translate(rhs, -fin(stageOxDp, 0f), -fin(stageOyDp, 0f), 0f);
            mat4Mul(tmp, rhs, stageMat);
            mat4Mul(stageMat, out, tmp);
            System.arraycopy(tmp, 0, out, 0, 16);
        }
        return out;
    }

    /**
     * Finds the nearest enclosing perspective stage of {@code index} (walking through
     * {@code preserve-3d} chains, stopping at hoisted overlay boundaries) and writes
     * {@code [stagePerspectiveDp, stageOriginLocalXDp, stageOriginLocalYDp]} into {@code out3}.
     * Returns {@code true} iff such a stage exists. Allocates nothing.
     */
    public boolean stagePerspectiveOrigin(
            SceneReader s, TableReader table, int index, Transform2D scratchAnc, float[] out3) {
        out3[0] = 0f; out3[1] = 0f; out3[2] = 0f;
        if (table == null || index <= 0 || SceneSemantics.isHoisted(s, index)) return false;
        int cur = SceneSemantics.boxParentIndex(s, index);
        for (int depth = 0; depth < 16 && cur > 0; depth++) {
            scratchAnc.read(s, table, cur);
            if (scratchAnc.hasPerspective() && !scratchAnc.hasTransformOps()) {
                out3[0] = scratchAnc.perspective;
                out3[1] = fin(s.x(cur), 0f) + scratchAnc.perspectiveOriginX * Math.max(0f, fin(s.width(cur), 0f)) - fin(s.x(index), 0f);
                out3[2] = fin(s.y(cur), 0f) + scratchAnc.perspectiveOriginY * Math.max(0f, fin(s.height(cur), 0f)) - fin(s.y(index), 0f);
                return true;
            }
            if (!scratchAnc.isPreserve3D() || SceneSemantics.isHoisted(s, cur)) break;
            cur = SceneSemantics.boxParentIndex(s, cur);
        }
        return false;
    }

    /** Writes child-only stage perspective matrix into {@code out[0..16]} when {@code hasPerspective() && !hasTransformOps()}. */
    public boolean childPerspectiveMatrix(float x, float y, float width, float height, float[] out) {
        return childPerspectiveMatrix(x, y, width, height, out, new float[16], new float[16], new float[16]);
    }

    /** Zero-allocation {@link #childPerspectiveMatrix} using caller-owned 16-float scratch buffers. */
    public boolean childPerspectiveMatrix(
            float x, float y, float width, float height, float[] out, float[] p, float[] t, float[] tmp) {
        if (!hasPerspective() || hasTransformOps()) return false;
        final float w = Float.isFinite(width) ? Math.max(width, 0f) : 0f;
        final float h = Float.isFinite(height) ? Math.max(height, 0f) : 0f;
        final float cx = fin(x, 0f) + perspectiveOriginX * w, cy = fin(y, 0f) + perspectiveOriginY * h;
        mat4Translate(out, cx, cy, 0f);
        mat4Perspective(p, perspective);
        mat4Mul(out, p, tmp);
        mat4Translate(t, -cx, -cy, 0f);
        mat4Mul(tmp, t, out);
        return true;
    }

    /** Reusable zero-allocation scratch buffers for {@link #isBackfaceCulled(SceneReader, TableReader, int, BackfaceScratch)}. */
    public static final class BackfaceScratch {
        final int[] chain = new int[16];
        final float[] mat = new float[16];
        final float[] local = new float[16];
        final float[] tmp = new float[16];
        final float[] rhs = new float[16];
        final float[] p = new float[16];
        final Transform2D tf = new Transform2D();
    }

    /** Returns this node's own perspective or the nearest enclosing perspective stage's perspective (dp). */
    public float effectivePerspective(SceneReader s, TableReader table, int index) {
        if (hasPerspective()) return perspective;
        if (table == null) return 0f;
        final Transform2D anc = new Transform2D();
        int cur = SceneSemantics.boxParentIndex(s, index);
        for (int depth = 0; depth < 16 && cur > 0; depth++) {
            anc.read(s, table, cur);
            if (anc.hasPerspective() && !anc.hasTransformOps()) return anc.perspective;
            if (!anc.isPreserve3D()) break;
            cur = SceneSemantics.boxParentIndex(s, cur);
        }
        return 0f;
    }

    /**
     * Returns {@code true} when this node has {@code backface-visibility: hidden} and its
     * accumulated 4x4 surface matrix faces away from the viewer.
     */
    public boolean isBackfaceCulled(SceneReader s, TableReader table, int index) {
        if (!isBackfaceHidden() || table == null) return false;
        return isBackfaceCulled(s, table, index, new BackfaceScratch());
    }

    /** Zero-allocation {@link #isBackfaceCulled(SceneReader, TableReader, int)} using reusable {@code scratch}. */
    public boolean isBackfaceCulled(SceneReader s, TableReader table, int index, BackfaceScratch scratch) {
        if (!isBackfaceHidden() || table == null) return false;
        final int[] chain = scratch.chain;
        int n = 0;
        for (int cur = index; cur > 0 && n < 16; cur = SceneSemantics.boxParentIndex(s, cur)) {
            chain[n++] = cur;
            if (SceneSemantics.isHoisted(s, cur)) break;
        }
        final float[] mat = scratch.mat, local = scratch.local, tmp = scratch.tmp, rhs = scratch.rhs, p = scratch.p;
        mat4Identity(mat);
        final Transform2D tf = scratch.tf;
        for (int k = n - 1; k >= 0; k--) {
            final int ci = chain[k];
            tf.read(s, table, ci);
            final float rx = fin(s.x(ci), 0f), ry = fin(s.y(ci), 0f);
            final float rw = Math.max(0f, fin(s.width(ci), 0f)), rh = Math.max(0f, fin(s.height(ci), 0f));
            if (tf.hasTransformOps()) {
                tf.matrix3D(rx, ry, rw, rh, tf.perspective, local, tmp, rhs);
                mat4Mul(mat, local, tmp);
                System.arraycopy(tmp, 0, mat, 0, 16);
            }
            if (k > 0) {
                if (!tf.isPreserve3D()) mat4FlattenZ(mat);
                if (tf.childPerspectiveMatrix(rx, ry, rw, rh, local, p, rhs, tmp)) {
                    mat4Mul(mat, local, tmp);
                    System.arraycopy(tmp, 0, mat, 0, 16);
                }
            }
        }
        final float cx = fin(s.x(index), 0f) + Math.max(0f, fin(s.width(index), 0f)) * 0.5f;
        final float cy = fin(s.y(index), 0f) + Math.max(0f, fin(s.height(index), 0f)) * 0.5f;
        return mat4IsBackface(mat, cx, cy);
    }

    /** CSS Transforms Level 2 backface check on a column-major 4x4 matrix {@code m[0..16]}. */
    public static boolean mat4IsBackface(float[] m, float cx, float cy) {
        final double wCenter = (double) m[3] * cx + (double) m[7] * cy + m[15];
        if (!Double.isFinite(wCenter) || wCenter <= 1e-6) return true;
        final double h00 = m[0], h01 = m[4], h02 = m[12];
        final double h10 = m[1], h11 = m[5], h12 = m[13];
        final double h20 = m[3], h21 = m[7], h22 = m[15];
        final double c22 = h00 * (h11 * h22 - h12 * h21) - h01 * (h10 * h22 - h12 * h20) + h02 * (h10 * h21 - h11 * h20);
        final double s0 = (double) m[0] * m[5] - (double) m[1] * m[4];
        final double s1 = (double) m[0] * m[6] - (double) m[2] * m[4];
        final double s2 = (double) m[0] * m[7] - (double) m[3] * m[4];
        final double s3 = (double) m[1] * m[6] - (double) m[2] * m[5];
        final double s4 = (double) m[1] * m[7] - (double) m[3] * m[5];
        final double s5 = (double) m[2] * m[7] - (double) m[3] * m[6];
        final double c5 = (double) m[10] * m[15] - (double) m[11] * m[14];
        final double c4 = (double) m[9] * m[15] - (double) m[11] * m[13];
        final double c3 = (double) m[9] * m[14] - (double) m[10] * m[13];
        final double c2 = (double) m[8] * m[15] - (double) m[11] * m[12];
        final double c1 = (double) m[8] * m[14] - (double) m[10] * m[12];
        final double c0 = (double) m[8] * m[13] - (double) m[9] * m[12];
        final double det = s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0;
        if (!Double.isFinite(det) || Math.abs(det) < 1e-10) return !Double.isFinite(c22) || c22 <= 1e-6;
        final double inv22 = c22 / det;
        return !Double.isFinite(inv22) || inv22 <= 1e-6;
    }

    public static void mat4Identity(float[] m) {
        for (int i = 0; i < 16; i++) m[i] = 0f;
        m[0] = m[5] = m[10] = m[15] = 1f;
    }

    public static void mat4FlattenZ(float[] m) { m[8] = m[9] = m[10] = m[11] = 0f; }

    public static void mat4Mul(float[] a, float[] b, float[] out) {
        for (int col = 0; col < 4; col++) {
            final float b0 = b[col * 4], b1 = b[col * 4 + 1], b2 = b[col * 4 + 2], b3 = b[col * 4 + 3];
            out[col * 4]     = a[0] * b0 + a[4] * b1 + a[8] * b2 + a[12] * b3;
            out[col * 4 + 1] = a[1] * b0 + a[5] * b1 + a[9] * b2 + a[13] * b3;
            out[col * 4 + 2] = a[2] * b0 + a[6] * b1 + a[10] * b2 + a[14] * b3;
            out[col * 4 + 3] = a[3] * b0 + a[7] * b1 + a[11] * b2 + a[15] * b3;
        }
    }

    private static void mat4Translate(float[] m, float tx, float ty, float tz) {
        mat4Identity(m); m[12] = tx; m[13] = ty; m[14] = tz;
    }

    private static void mat4Scale(float[] m, float sx, float sy, float sz) {
        mat4Identity(m); m[0] = sx; m[5] = sy; m[10] = sz;
    }

    private static void mat4Perspective(float[] m, float d) {
        mat4Identity(m); if (Float.isFinite(d) && d > EPS) m[11] = -1f / d;
    }

    private static void mat4RotateX(float[] m, float deg) {
        mat4Identity(m);
        final double r = Math.toRadians(deg); final float s = (float) Math.sin(r), c = (float) Math.cos(r);
        m[5] = c; m[6] = s; m[9] = -s; m[10] = c;
    }

    private static void mat4RotateY(float[] m, float deg) {
        mat4Identity(m);
        final double r = Math.toRadians(deg); final float s = (float) Math.sin(r), c = (float) Math.cos(r);
        m[0] = c; m[2] = -s; m[8] = s; m[10] = c;
    }

    private static void mat4RotateZ(float[] m, float deg) {
        mat4Identity(m);
        final double r = Math.toRadians(deg); final float s = (float) Math.sin(r), c = (float) Math.cos(r);
        m[0] = c; m[1] = s; m[4] = -s; m[5] = c;
    }

    private static void mat4SkewX(float[] m, float deg) {
        mat4Identity(m);
        m[4] = safeSkewTan(deg);
    }

    private static void mat4SkewY(float[] m, float deg) {
        mat4Identity(m);
        m[1] = safeSkewTan(deg);
    }

    /** Unified near-eye projective divisor cutoff matching {@code packages/core/tables} {@code W_EPS}. */
    public static final float NEAR_EYE_EPS = 1e-6f;

    /** True when platform translation/scale/rotation properties cannot express this transform alone. */
    public boolean isCanvasMatrixNeeded(float effectivePerspectiveDp) {
        final boolean stage = !hasPerspective() && Float.isFinite(effectivePerspectiveDp) && effectivePerspectiveDp > NEAR_EYE_EPS;
        return isCanvasMatrixNeeded(stage ? effectivePerspectiveDp : 0f, stage, 0f, 0f, 0f, 0f);
    }

    /** Full stage-aware check: true for skew, non-separable 2D rotate+scale, perspective translateZ, dual perspective, or off-center stage 3D. */
    public boolean isCanvasMatrixNeeded(
            float stagePerspDp, boolean hasStagePersp, float stageOxDp, float stageOyDp, float widthDp, float heightDp) {
        if (!hasTransformOps()) return false;
        final boolean validStage = hasStagePersp && Float.isFinite(stagePerspDp) && stagePerspDp > NEAR_EYE_EPS;
        final boolean skewed = safeSkewDeg(skewX) != 0f || safeSkewDeg(skewY) != 0f;
        final boolean perspTranslateZ = (hasPerspective() || validStage) && Math.abs(translateZ) > NEAR_EYE_EPS;
        final boolean dualPersp = hasPerspective() && validStage && has3D();
        final boolean offCenterStage3D = validStage && has3D() && (widthDp > 0f || heightDp > 0f)
                && (Math.abs(stageOxDp - originX * widthDp) > 1e-3f || Math.abs(stageOyDp - originY * heightDp) > 1e-3f);
        return skewed || perspTranslateZ || dualPersp || offCenterStage3D || (!has3D() && !isRotateScaleSeparable());
    }

    /** Unified near-eye perspective Z scale factor {@code 1 / (1 - tz / d)} ({@code 1f} inactive, {@code 0f} at/behind eye). */
    public static float perspectiveZScale(float translateZ, float perspectiveDp) {
        if (!Float.isFinite(perspectiveDp) || perspectiveDp <= NEAR_EYE_EPS
                || !Float.isFinite(translateZ) || Math.abs(translateZ) <= NEAR_EYE_EPS) {
            return 1f;
        }
        final float w = 1f - translateZ / perspectiveDp;
        return Float.isFinite(w) && w > NEAR_EYE_EPS ? (1f / w) : 0f;
    }

    /** {@link #purePerspectiveScale(float, boolean)} for an effective perspective distance. */
    public float purePerspectiveScale(float effectivePerspectiveDp) {
        final boolean stage = !hasPerspective() && Float.isFinite(effectivePerspectiveDp) && effectivePerspectiveDp > NEAR_EYE_EPS;
        return purePerspectiveScale(stage ? effectivePerspectiveDp : 0f, stage);
    }

    /** Uniform Z projection factor when projection is needed only for single-perspective {@code translate_z}, else {@code Float.NaN}. */
    public float purePerspectiveScale(float stagePerspDp, boolean hasStagePersp) {
        final boolean validStage = hasStagePersp && Float.isFinite(stagePerspDp) && stagePerspDp > NEAR_EYE_EPS;
        final boolean own = hasPerspective();
        if ((!own && !validStage) || (own && validStage) || Math.abs(translateZ) <= NEAR_EYE_EPS) return Float.NaN;
        if (Math.abs(rotateX) > NEAR_EYE_EPS || Math.abs(rotateY) > NEAR_EYE_EPS
                || safeSkewDeg(skewX) != 0f || safeSkewDeg(skewY) != 0f || !isRotateScaleSeparable()) {
            return Float.NaN;
        }
        return perspectiveZScale(translateZ, validStage ? stagePerspDp : perspective);
    }

    /** Camera distance in units of {@code densityDpi} (eye {@code 72 px/in}); {@code 0} keeps platform default. */
    public float cameraDistance(float perspectiveDp, float density) {
        if (Float.isFinite(perspectiveDp) && perspectiveDp > NEAR_EYE_EPS) return perspectiveDp * density / 72f;
        return Math.abs(rotateX) > NEAR_EYE_EPS || Math.abs(rotateY) > NEAR_EYE_EPS ? 1e4f : 0f;
    }

    private static float fin(float v, float fallback) { return Float.isFinite(v) ? v : fallback; }
    private static float clamp01(float v) { return Math.max(0f, Math.min(1f, v)); }
}
