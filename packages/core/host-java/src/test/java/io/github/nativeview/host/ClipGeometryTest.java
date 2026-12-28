package io.github.nativeview.host;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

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

        // Canonical 68-byte BoxShape::Rect (4 CornerKind::Squircle corners) wire encoding.
        final ByteBuffer encoded = ByteBuffer.allocate(ClipGeometry.CONTINUOUS_RRECT_BYTES).order(ByteOrder.LITTLE_ENDIAN);
        ClipGeometry.encodeContinuousRRect(20f, encoded);
        c.eq(encoded.remaining(), ClipGeometry.CONTINUOUS_RRECT_BYTES, "continuous rrect byte length");
        c.eq(encoded.getInt(0), 1, "TAG_RECT = 1");
        for (int i = 0; i < 4; i++) {
            final int base = (1 + i * 4) * 4;
            c.that(encoded.getFloat(base) == 0f, "corner pct == 0");
            c.that(encoded.getFloat(base + 4) == 20f, "corner px == 20");
            c.eq(encoded.getInt(base + 8), 1, "corner kind == Squircle (1)");
            c.that(encoded.getFloat(base + 12) == 0f, "corner param == 0");
        }

        // Sharp-rect fast path (`radius <= 0`) emits 1 move, 3 lines, 1 close without JNI.
        final int[] sharpCounts = new int[4];
        ClipGeometry.emitContinuousRRect(10f, 20f, 200f, 120f, 0f, new ClipGeometry.PathSink() {
            @Override public void moveTo(float x, float y) { sharpCounts[0]++; }
            @Override public void lineTo(float x, float y) { sharpCounts[1]++; }
            @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) { sharpCounts[2]++; }
            @Override public void close() { sharpCounts[3]++; }
        });
        c.that(sharpCounts[0] == 1 && sharpCounts[1] == 3 && sharpCounts[2] == 0 && sharpCounts[3] == 1,
                "sharp rrect emits 4-edge rect");

        // Non-zero radius delegates directly to BoxShapeNative (`nv_box_shape_resolve` / `nv_box_shape_contains_point`).
        final int[] backendCalls = new int[2];
        final float[] capturedRadius = new float[1];
        BoxShapeNative.setTestBackend(new BoxShapeNative.Backend() {
            @Override
            public int resolveBoxShape(
                    byte[] shapeBytes, float x, float y, float w, float h, float insetPx,
                    byte[] outVerbs, float[] outCoords, int[] outCounts) {
                backendCalls[0]++;
                final ByteBuffer bb = ByteBuffer.wrap(shapeBytes).order(ByteOrder.LITTLE_ENDIAN);
                c.eq(shapeBytes.length, ClipGeometry.CONTINUOUS_RRECT_BYTES, "resolve receives 68-byte rect");
                c.eq(bb.getInt(0), 1, "resolve TAG_RECT");
                capturedRadius[0] = bb.getFloat(8);
                outVerbs[0] = BoxShapeNative.VERB_MOVE_TO;
                outCoords[0] = x; outCoords[1] = y;
                outVerbs[1] = BoxShapeNative.VERB_CLOSE;
                outCounts[0] = 2; outCounts[1] = 2;
                return BoxShapeNative.STATUS_OK;
            }

            @Override
            public boolean boxShapeContainsPoint(byte[] shapeBytes, float px, float py, float w, float h) {
                backendCalls[1]++;
                return shapeBytes.length == ClipGeometry.CONTINUOUS_RRECT_BYTES
                        && px >= 0f && py >= 0f && px <= w && py <= h;
            }
        });
        try {
            final int[] counts = new int[2];
            ClipGeometry.emitContinuousRRect(10f, 20f, 200f, 120f, 20f, new ClipGeometry.PathSink() {
                @Override public void moveTo(float x, float y) { counts[0]++; }
                @Override public void lineTo(float x, float y) {}
                @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) {}
                @Override public void close() { counts[1]++; }
            });
            c.eq(backendCalls[0], 1, "emitContinuousRRect delegates to BoxShapeNative");
            c.that(capturedRadius[0] == 20f, "radius forwarded in BoxShape::Rect");
            c.that(counts[0] == 1 && counts[1] == 1, "sink received verbs from BoxShapeNative");
            c.that(ClipGeometry.continuousRRectContainsPoint(10f, 20f, 200f, 120f, 20f, 110f, 80f),
                    "containsPoint delegates to BoxShapeNative");
            c.eq(backendCalls[1], 1, "containsPoint invoked backend once");
        } finally {
            BoxShapeNative.setTestBackend(null);
        }

        // P0 #3: Without JNI loaded (testBackend == null), ClipGeometry falls back cleanly without UnsatisfiedLinkError.
        final int[] fbCounts = new int[4];
        ClipGeometry.emitContinuousRRect(10f, 20f, 200f, 120f, 20f, new ClipGeometry.PathSink() {
            @Override public void moveTo(float x, float y) { fbCounts[0]++; }
            @Override public void lineTo(float x, float y) { fbCounts[1]++; }
            @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) { fbCounts[2]++; }
            @Override public void close() { fbCounts[3]++; }
        });
        c.that(fbCounts[0] == 1 && fbCounts[1] == 4 && fbCounts[2] == 4 && fbCounts[3] == 1,
                "pure-JVM fallback emits 4 circular corner cubics without JNI");
        c.that(ClipGeometry.continuousRRectContainsPoint(10f, 20f, 200f, 120f, 0f, 11f, 21f),
                "radius<=0 short-circuits to axis-aligned bounds hit");
        c.that(!ClipGeometry.continuousRRectContainsPoint(10f, 20f, 200f, 120f, 0f, 9f, 21f),
                "radius<=0 misses outside bounds");
        c.that(ClipGeometry.continuousRRectContainsPoint(10f, 20f, 200f, 120f, 20f, 110f, 80f),
                "pure-JVM fallback center hits");
        c.that(!ClipGeometry.continuousRRectContainsPoint(10f, 20f, 200f, 120f, 20f, 11f, 21f),
                "pure-JVM fallback rounded corner misses");

        // P1 #8: Huge radii clamp to 0.5*min(w, h) before encoding.
        final int[] hugeCounts = new int[4];
        ClipGeometry.emitContinuousRRect(0f, 0f, 200f, 120f, Float.MAX_VALUE, new ClipGeometry.PathSink() {
            @Override public void moveTo(float x, float y) { hugeCounts[0]++; }
            @Override public void lineTo(float x, float y) { hugeCounts[1]++; }
            @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) { hugeCounts[2]++; }
            @Override public void close() { hugeCounts[3]++; }
        });
        c.that(hugeCounts[0] == 1 && hugeCounts[2] == 4 && hugeCounts[3] == 1,
                "huge Float.MAX_VALUE radius clamps cleanly");
        c.that(!ClipGeometry.continuousRRectContainsPoint(0f, 0f, 200f, 120f, Float.POSITIVE_INFINITY, 2f, 2f),
                "infinite radius corner misses cleanly");

        // `resolveAxisStops`.
        c.that(ClipGeometry.FadingEdge.resolveAxisStops(0f, 500f, 200f, 40f, pos, alp) && alp[0] == 1f && alp[3] == 0f,
                "resolveAxisStops at top");
    }
}
