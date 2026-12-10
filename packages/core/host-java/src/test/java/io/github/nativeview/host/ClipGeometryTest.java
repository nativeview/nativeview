package io.github.nativeview.host;

final class ClipGeometryTest {
    private ClipGeometryTest() {}

    static void run(Check c) {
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

        // `resolveAxisStops`.
        c.that(ClipGeometry.FadingEdge.resolveAxisStops(0f, 500f, 200f, 40f, pos, alp) && alp[0] == 1f && alp[3] == 0f,
                "resolveAxisStops at top");
    }
}
