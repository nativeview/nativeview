package io.github.nativeview.host;

/** {@link Transform2D} against the reference {@code Transform2D::to_surface_matrix_2d}. */
final class Transform2DTest {
    private Transform2DTest() {}

    private static boolean maps(float[] m, float x, float y, float ex, float ey) {
        return Math.abs(m[0] * x + m[2] * y + m[4] - ex) < 1e-4f && Math.abs(m[1] * x + m[3] * y + m[5] - ey) < 1e-4f;
    }

    static void run(Check c) {
        final float[] m = new float[6];
        final Transform2D t = new Transform2D();
        c.that(t.isIdentity() && maps(t.matrix(0, 0, 100, 50, m), 7, 9, 7, 9), "identity");
        c.that(t.set(0, 0, 1, 1, 0, 0f, 1f).isIdentity(), "origin alone is identity");
        c.that(maps(t.set(10, -5, 1, 1, 0, 0.5f, 0.5f).matrix(0, 0, 100, 50, m), 0, 0, 10, -5), "translate");
        t.set(0, 0, 2, 2, 0, 0.5f, 0.5f).matrix(0, 0, 100, 50, m);
        c.that(maps(m, 50, 25, 50, 25) && maps(m, 0, 0, -50, -25), "scale about center");
        t.set(0, 0, 1, 1, 90, 0.5f, 0.5f).matrix(0, 0, 100, 50, m);
        c.that(maps(m, 0, 0, 75, -25) && maps(m, 100, 0, 75, 75), "rotate 90deg clockwise about center");
        t.set(0, 0, 1, 0.5f, 0, 0.5f, 1f).matrix(0, 0, 20, 100, m);
        c.that(maps(m, 0, 100, 0, 100) && maps(m, 0, 0, 0, 50), "bottom-anchored scaleY");
        t.set(0, 0, 2, 1, 90, 0f, 0f).matrix(0, 0, 10, 10, m);
        c.that(maps(m, 1, 0, 0, 1) && maps(m, 0, 1, -2, 0), "S * R order");
        c.that(!t.isRotateScaleSeparable(), "non-uniform scale + rotation is not T*R*S");
        c.that(t.set(0, 0, 2, 2, 30, 0.5f, 0.5f).isRotateScaleSeparable(), "uniform scale + rotation is T*R*S");
        t.set(0, 0, 1, 1, 90, 0.5f, 0.5f).matrix(40, 40, 80, 40, m);
        c.that(maps(m, 80, 60, 80, 60) && maps(m, 40, 40, 100, 20), "surface offset");
        t.set(Float.NaN, Float.POSITIVE_INFINITY, Float.NaN, Float.NEGATIVE_INFINITY, Float.NaN, 7f, Float.NaN);
        c.that(t.isIdentity() && t.originX == 1f && t.originY == 0.5f && t.scaleY == 1f, "sealing");
        t.set(5, 0, 2, 2, 45, 0.5f, 0.5f).matrix(0, 0, Float.NaN, -3f, m);
        c.that(Math.abs(m[4] - 5f) < 1e-4f && Math.abs(m[5]) < 1e-4f, "degenerate box keeps a finite pivot at 0");
        // 3D matrix composition & backface check.
        final float[] m4 = new float[16];
        t.set3D(0, 0, 1, 1, 0, 0.5f, 0.5f, 0, 45f, 0, 500f, 0.5f, 0.5f,
                io.github.nativeview.host.generated.NvTables.Values.TransformStyle.PRESERVE3D,
                io.github.nativeview.host.generated.NvTables.Values.BackfaceVisibility.HIDDEN);
        c.that(t.has3D() && t.isPreserve3D() && t.isBackfaceHidden(), "3D flags");
        t.matrix3D(0, 0, 100, 100, m4);
        c.that(!Transform2D.mat4IsBackface(m4, 50, 50), "45deg faces forward");
        t.set3D(0, 0, 1, 1, 0, 0.5f, 0.5f, 0, 180f, 0, 500f, 0.5f, 0.5f, 0, 1);
        t.matrix3D(0, 0, 100, 100, m4);
        c.that(Transform2D.mat4IsBackface(m4, 50, 50), "180deg faces backward");
        // Skew 2D + singularity clamping + non-separable flag.
        t.set3D(0, 0, 1, 1, 0, 0f, 0f, 0, 0, 0, 0, 0.5f, 0.5f, 0, 0, 45f, 0f);
        c.that(!t.isIdentity() && t.hasTransformOps() && !t.has3D(), "skew ops flags");
        c.that(!t.isRotateScaleSeparable(), "skew is not rotate-scale separable");
        c.that(maps(t.matrix(0, 0, 100, 100, m), 10, 20, 30, 20), "skewX(45) maps (10,20) -> (30,20)");
        c.that(Float.isFinite(Transform2D.safeSkewTan(90f)) && Math.abs(Transform2D.safeSkewDeg(-90f) + 89.9f) < 1e-4f, "skew singularity clamp");
        // Conic BackgroundFill roundtrip + strict validation.
        final BackgroundFill conic = BackgroundFill.conic(0.25f, 0.75f, (float) (Math.PI * 0.5),
                new float[]{0f, 1f}, new int[]{0xFF0000FF, 0xFFFF0000});
        c.that(conic.isConic() && conic.isGradient(), "conic flags");
        final BackgroundFill decoded = BackgroundFill.decode(java.nio.ByteBuffer.wrap(conic.encode()));
        c.that(conic.equals(decoded), "conic encode/decode roundtrip");
        final byte[] badUnsorted = conic.encode();
        java.nio.ByteBuffer.wrap(badUnsorted).order(java.nio.ByteOrder.LITTLE_ENDIAN).putFloat(20, 0.8f).putFloat(28, 0.2f);
        c.that(BackgroundFill.decode(java.nio.ByteBuffer.wrap(badUnsorted)) == null, "reject unsorted conic stops");
    }
}
