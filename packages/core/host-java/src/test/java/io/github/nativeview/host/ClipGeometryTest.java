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
        final float[] firstMove = new float[2];
        final float[] firstLine = new float[2];
        final float[][] cubics = new float[12][6];
        ClipGeometry.emitContinuousRRect(10f, 20f, 200f, 120f, 20f, new ClipGeometry.PathSink() {
            @Override public void moveTo(float x, float y) { firstMove[0] = x; firstMove[1] = y; counts[0]++; }
            @Override public void lineTo(float x, float y) { if (counts[1] == 0) { firstLine[0] = x; firstLine[1] = y; } counts[1]++; }
            @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) {
                if (counts[2] < 12) cubics[counts[2]] = new float[]{c1x, c1y, c2x, c2y, x, y};
                counts[2]++;
            }
            @Override public void close() { counts[3]++; }
        });
        c.that(counts[0] == 1 && counts[1] == 4 && counts[2] == 12 && counts[3] == 1, "continuous rrect emits 12 cubics");
        c.that(Math.abs(firstMove[0] - 40.57330f) < 1e-4f && Math.abs(firstMove[1] - 20f) < 1e-4f, "golden squircle moveTo");
        c.that(Math.abs(firstLine[0] - 179.42670f) < 1e-4f && Math.abs(firstLine[1] - 20f) < 1e-4f, "golden squircle lineTo");
        c.that(Math.abs(cubics[0][0] - 190.99283f) < 1e-4f && Math.abs(cubics[0][2] - 194.80157f) < 1e-4f
                && Math.abs(cubics[0][4] - 199.07981f) < 1e-4f && Math.abs(cubics[0][5] - 22.17987f) < 1e-4f, "golden squircle cubic0");
        c.that(Math.abs(cubics[1][0] - 202.84305f) < 1e-4f && Math.abs(cubics[1][1] - 24.09734f) < 1e-4f
                && Math.abs(cubics[1][4] - 207.82013f) < 1e-4f && Math.abs(cubics[1][5] - 30.92019f) < 1e-4f, "golden squircle cubic1");
        c.that(Math.abs(cubics[2][1] - 35.19842f) < 1e-4f && Math.abs(cubics[2][3] - 39.00717f) < 1e-4f
                && Math.abs(cubics[2][5] - 50.57330f) < 1e-4f, "golden squircle cubic2");

        // `resolveInsetRect`, `containsPoint` (EvenOdd star + inset), and `resolveAxisStops`.
        final ClipGeometry.ClipShape insetPx = new ClipGeometry.ClipShape(
                ClipGeometry.ClipShape.KIND_INSET, 10f, 20f, 10f, 20f, 12f, null);
        final ClipGeometry.ClipShape.InsetRect ir = insetPx.resolveInsetRect(100f, 100f, 1f);
        c.that(ir != null && ir.x == 20f && ir.y == 10f && ir.w == 60f && ir.h == 80f && ir.radius == 12f, "resolveInsetRect");
        c.that(insetPx.resolveInsetRect(30f, 100f, 1f) == null, "degenerate inset rect returns null");
        c.that(insetPx.containsPoint(50f, 50f, 100f, 100f), "inset center inside");
        c.that(!insetPx.containsPoint(21f, 11f, 100f, 100f), "inset corner outside");
        final ClipGeometry.ClipShape star = new ClipGeometry.ClipShape(
                ClipGeometry.ClipShape.KIND_POLYGON, 0f, 0f, 0f, 0f, 0f,
                new float[]{0.5f, 0f, 0.8f, 1f, 0f, 0.38f, 1f, 0.38f, 0.2f, 1f});
        c.that(!star.containsPoint(50f, 52f, 100f, 100f), "evenodd star center excluded");
        c.that(star.containsPoint(50f, 20f, 100f, 100f), "evenodd star tip included");
        c.that(ClipGeometry.FadingEdge.resolveAxisStops(0f, 500f, 200f, 40f, pos, alp) && alp[0] == 1f && alp[3] == 0f,
                "resolveAxisStops at top");
    }
}
