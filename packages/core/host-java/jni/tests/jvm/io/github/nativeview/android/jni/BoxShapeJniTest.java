package io.github.nativeview.android.jni;

import io.github.nativeview.host.BoxShapeNative;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/** Desktop JVM JNI suite exercising {@link BoxShapeNative} against live {@code libnv_runtime} with {@code -Xcheck:jni}. */
public final class BoxShapeJniTest {
    private BoxShapeJniTest() {}

    private static byte[] encodeRoundedPolygon(float[][] verts) {
        final ByteBuffer buf = ByteBuffer.allocate((2 + verts.length * 6) * 4).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(2); // TAG_ROUNDED_POLYGON
        buf.putInt(verts.length);
        for (float[] v : verts) {
            for (int i = 0; i < 6; i++) buf.putFloat(v[i]);
        }
        return buf.array();
    }

    private static byte[] encodeCheckBadgeCutout(float r) {
        final float c = (float) (r * Math.sqrt(2.0));
        return encodeRoundedPolygon(new float[][] {
                { 0f, 0f, 0f, c, r, 0f },
                { 0f, c, 0f, 2f * c, r, 0f },
                { 0f, 2f * c, 0f, c, r, 0f },
                { 0f, c, 0f, 0f, r, 0f },
                { 1f, 0f, 0f, 0f, r, 0f },
                { 1f, 0f, 1f, 0f, r, 0f },
                { 0f, 0f, 1f, 0f, r, 0f },
        });
    }

    public static void main(String[] args) {
        System.loadLibrary("nv_android_shell");
        final Expect ex = new Expect();
        final float r = 16f;
        final float c = (float) (r * Math.sqrt(2.0));
        final byte[] cutout = encodeCheckBadgeCutout(r);

        // Sizing query with null output arrays returns STATUS_TRUNCATED (2) with required counts.
        final int[] counts = new int[2];
        final int queryStatus = BoxShapeNative.resolveBoxShape(cutout, 0f, 0f, 240f, 120f, 0f, null, null, counts);
        ex.eq(queryStatus, BoxShapeNative.STATUS_TRUNCATED, "sizing query returns truncated");
        ex.that(counts[0] >= 8 && counts[1] >= 16, "sizing query reports positive counts");

        // Resolve via Scratch helper.
        final BoxShapeNative.Scratch scratch = new BoxShapeNative.Scratch();
        final int[] stats = new int[4]; // move, line, cubic, close
        final boolean ok = scratch.resolve(cutout, 0f, 0f, 240f, 120f, 0f, new BoxShapeNative.PathSink() {
            @Override public void moveTo(float x, float y) { stats[0]++; }
            @Override public void lineTo(float x, float y) { stats[1]++; }
            @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) { stats[2]++; }
            @Override public void close() { stats[3]++; }
        });
        ex.that(ok, "cutout resolves cleanly");
        ex.eq(stats[0], 1, "1 MoveTo");
        ex.that(stats[2] >= 7, "at least 7 CubicTo arcs");
        ex.eq(stats[3], 1, "1 Close");

        // 180-degree check-badge cutout hit-testing parity with Rust tests.
        ex.that(!BoxShapeNative.boxShapeContainsPoint(cutout, c, c, 240f, 120f), "badge center misses card");
        ex.that(!BoxShapeNative.boxShapeContainsPoint(cutout, 2f, 2f, 240f, 120f), "top-left corner misses");
        ex.that(!BoxShapeNative.boxShapeContainsPoint(cutout, c + r * 0.65f, c + r * 0.65f, 240f, 120f), "cutout cavity misses");
        final float diag = (float) ((r + 1.5f) / Math.sqrt(2.0));
        ex.that(BoxShapeNative.boxShapeContainsPoint(cutout, c + diag, c + diag, 240f, 120f), "just outside hug arc hits");
        ex.that(BoxShapeNative.boxShapeContainsPoint(cutout, 210f, 90f, 240f, 120f), "card interior hits");
        ex.that(!BoxShapeNative.boxShapeContainsPoint(cutout, 239f, 119f, 240f, 120f), "rounded bottom-right misses");

        // Complex polygon (> 128 verbs) exercises heap fallback in JNI and scratch growth in Java.
        final float[][] star = new float[80][6];
        for (int i = 0; i < 80; i++) {
            final double a = (i * 2.0 * Math.PI) / 80.0;
            final float rad = (i % 2 == 0) ? 0.48f : 0.28f;
            star[i][0] = 0.5f + (float) (rad * Math.cos(a));
            star[i][2] = 0.5f + (float) (rad * Math.sin(a));
            star[i][4] = 2f;
        }
        final byte[] starBytes = encodeRoundedPolygon(star);
        final int[] starVerbs = { 0 };
        ex.that(scratch.resolve(starBytes, 0f, 0f, 200f, 200f, 0f, new BoxShapeNative.PathSink() {
            @Override public void moveTo(float x, float y) { starVerbs[0]++; }
            @Override public void lineTo(float x, float y) { starVerbs[0]++; }
            @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) { starVerbs[0]++; }
            @Override public void close() { starVerbs[0]++; }
        }), "complex star resolves");
        ex.that(starVerbs[0] > 128, "complex star > 128 verbs");

        // Malformed and invalid dimensions rejected cleanly without exceptions.
        ex.eq(BoxShapeNative.resolveBoxShape(new byte[] { 99, 0, 0, 0 }, 0f, 0f, 100f, 100f, 0f, new byte[8], new float[16], counts),
                BoxShapeNative.STATUS_INVALID, "invalid tag returns 0");
        ex.eq(BoxShapeNative.resolveBoxShape(cutout, 0f, 0f, 0f, 100f, 0f, new byte[8], new float[16], counts),
                BoxShapeNative.STATUS_INVALID, "zero width returns 0");
        ex.that(!BoxShapeNative.boxShapeContainsPoint(new byte[] { 99, 0, 0, 0 }, 50f, 50f, 100f, 100f), "invalid tag hit=false");
        ex.finish("BoxShapeJniTest");
    }
}
