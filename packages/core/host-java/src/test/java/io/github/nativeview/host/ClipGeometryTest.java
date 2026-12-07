package io.github.nativeview.host;

import java.nio.ByteBuffer;

final class ClipGeometryTest {
    private ClipGeometryTest() {}

    static void run(Check c) {
        final ClipGeometry.ClipShape[] shapes = {
            new ClipGeometry.ClipShape(ClipGeometry.ClipShape.KIND_NONE, 0f, 0f, 0f, 0f, 0f, null),
            new ClipGeometry.ClipShape(ClipGeometry.ClipShape.KIND_INSET, 0.1f, 0.2f, 0.15f, 0.05f, 8f, null),
            new ClipGeometry.ClipShape(ClipGeometry.ClipShape.KIND_CIRCLE, 0.5f, 0.5f, 0.4f, 0f, 0f, null),
            new ClipGeometry.ClipShape(ClipGeometry.ClipShape.KIND_ELLIPSE, 0.5f, 0.5f, 0.45f, 0.25f, 0f, null),
            new ClipGeometry.ClipShape(ClipGeometry.ClipShape.KIND_POLYGON, 0f, 0f, 0f, 0f, 0f,
                    new float[]{0.5f, 0f, 1f, 1f, 0f, 1f}),
        };
        for (ClipGeometry.ClipShape s : shapes) {
            final ClipGeometry.ClipShape dec = ClipGeometry.ClipShape.decode(ByteBuffer.wrap(s.encode()));
            c.that(s.equals(dec), "ClipShape roundtrip kind=" + s.kind);
        }
        c.that(!shapes[0].isActive(), "KIND_NONE inactive");
        c.that(shapes[2].isActive(), "KIND_CIRCLE active");
        c.that(ClipGeometry.ClipShape.decode(ByteBuffer.wrap(new byte[]{1, 2, 3})) == null, "unaligned rejected");
        c.that(ClipGeometry.ClipShape.decode(ByteBuffer.wrap(
                new ClipGeometry.ClipShape(ClipGeometry.ClipShape.KIND_CIRCLE, 0.5f, 0.5f, -1f, 0f, 0f, null).encode())) == null,
                "negative radius rejected");
        c.that(Math.abs(ClipGeometry.ClipShape.resolveCircleRadiusPx(0.5f, 100f, 100f) - 50f) < 0.01f, "circle radius 100x100");

        final float[] ext = new float[2];
        final float[] pos = new float[4];
        final float[] alp = new float[4];
        ClipGeometry.FadingEdge.computeExtents(0f, 500f, 200f, 40f, ext);
        c.that(ext[0] == 0f && Math.abs(ext[1] - 40f) < 1e-4f, "top fading edge extents");
        c.that(ClipGeometry.FadingEdge.maskStops(ext[0], ext[1], 200f, pos, alp), "top fading stops active");
        c.that(alp[0] == 1f && alp[3] == 0f, "top fading edge alphas");

        ClipGeometry.FadingEdge.computeExtents(100f, 500f, 200f, 40f, ext);
        c.that(Math.abs(ext[0] - 40f) < 1e-4f && Math.abs(ext[1] - 40f) < 1e-4f, "mid fading extents");
        c.that(ClipGeometry.FadingEdge.maskStops(ext[0], ext[1], 200f, pos, alp) && alp[0] == 0f && alp[3] == 0f, "mid fading alphas");

        final int[] counts = new int[4];
        ClipGeometry.emitContinuousRRect(0f, 0f, 200f, 120f, 20f, new ClipGeometry.PathSink() {
            @Override public void moveTo(float x, float y) { counts[0]++; }
            @Override public void lineTo(float x, float y) { counts[1]++; }
            @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) { counts[2]++; }
            @Override public void close() { counts[3]++; }
        });
        c.that(counts[0] == 1 && counts[1] == 4 && counts[2] == 12 && counts[3] == 1, "continuous rrect emits 12 cubics");
    }
}
