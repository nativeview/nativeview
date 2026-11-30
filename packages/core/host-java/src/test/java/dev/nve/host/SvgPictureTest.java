package dev.nve.host;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;

/**
 * {@link SvgPicture}: the shared cross-host fixture ({@code packages/modules/svg/tests/fixtures})
 * replayed onto a recording {@link SvgPicture.PathCanvas}: exact call stream (curves, fill rules,
 * strokes, unpainted / empty shapes), tint, ARGB conversion, {@code viewBoxTransform} parity with
 * Rust, implicit figures, and hostile payloads drawing nothing.
 */
final class SvgPictureTest {
    private SvgPictureTest() {}

    static final Path FIXTURES = Paths.get(System.getProperty("nve.svg.fixtures", "../../modules/svg/tests/fixtures"));

    static byte[] fixture() {
        try {
            return Files.readAllBytes(FIXTURES.resolve("native_paint.svgpic"));
        } catch (IOException e) {
            throw new IllegalStateException("svg fixture missing under " + FIXTURES.toAbsolutePath(), e);
        }
    }

    static final class Recorder implements SvgPicture.PathCanvas {
        final StringBuilder log = new StringBuilder();
        final StringBuilder paints = new StringBuilder();
        float scale, tx, ty;
        float lastMoveX = Float.NaN, lastMoveY = Float.NaN;

        @Override public void transform(float s, float x, float y) { scale = s; tx = x; ty = y; }
        @Override public void moveTo(float x, float y) { log.append('M'); lastMoveX = x; lastMoveY = y; }
        @Override public void lineTo(float x, float y) { log.append('L'); }
        @Override public void quadTo(float cx, float cy, float x, float y) { log.append('Q'); }
        @Override public void cubicTo(float a, float b, float c, float d, float x, float y) { log.append('C'); }
        @Override public void close() { log.append('Z'); }
        @Override public void reset() { log.append('_'); }

        @Override
        public void paint(boolean fill, int fillArgb, boolean evenOdd, boolean stroke, int strokeArgb, float width) {
            log.append('|');
            paints.append(fill ? String.format("F%08X%s", fillArgb, evenOdd ? "e" : "n") : "-")
                  .append(stroke ? String.format("S%08X@%s", strokeArgb, width) : "-").append(';');
        }
    }

    static void run(Check c) {
        final byte[] bytes = fixture();
        final Recorder r = new Recorder();
        c.that(SvgPicture.draw(bytes, 100f, 100f, false, 0, r), "svg: fixture draws");
        c.eq(r.log.toString(), "MLLLZMLLLZ|MLLLZMLLLZ|ML|MQZ|MCZ|MLLZ_MLLLZ|", "svg: native call stream");
        // Untinted `currentColor` paints are black at their opacity.
        c.eq(r.paints.toString(),
                "FFFFF0000e-;FFF000000n-;-S99000000@4.0;F99FF8000n-;FFFFF00FFn-;FFF00A0A0nSFF000000@2.0;",
                "svg: paints (ARGB, fill rule, stroke)");
        c.that(r.scale == 1f && r.tx == 0f && r.ty == 0f, "svg: identity transform at 100x100");

        final Recorder wide = new Recorder();
        c.that(SvgPicture.draw(bytes, 200f, 100f, false, 0, wide), "svg: wide draws");
        c.that(wide.scale == 1f && wide.tx == 50f && wide.ty == 0f, "svg: meet centers at +50");

        final Recorder tinted = new Recorder();
        SvgPicture.draw(bytes, 100f, 100f, true, 0xCCC06020, tinted);  // the fixture tint rgba(32, 96, 192, 204)
        c.eq(tinted.paints.toString(),
                "FFFFF0000e-;FCC2060C0n-;-S7A2060C0@4.0;F99FF8000n-;FFFFF00FFn-;FFF00A0A0nSCC2060C0@2.0;",
                "svg: tint reaches only currentColor paints, keeping their opacity");
        c.that(SvgPicture.argb(0x80332211) == 0x80112233, "svg: rgba -> argb");
        final int[][] rounding = {{204, 153, 122}, {255, 153, 153}, {204, 255, 204}, {255, 0, 0}, {0, 255, 0}, {128, 128, 64}, {128, 129, 65}, {3, 128, 2}, {254, 1, 1}};
        for (int[] v : rounding) {
            final int tint = 0x00C06020 | (v[0] << 24);
            c.that(SvgPicture.resolvePaint(v[1] << 24, true, true, tint) == (0x00C06020 | (v[2] << 24)),
                    "svg: resolvePaint " + v[0] + " x " + v[1]);
            c.that(SvgPicture.resolvePaint(0xFF | (v[1] << 24), false, true, tint) == (0xFF | (v[1] << 24)), "svg: fixed stays");
        }
        c.that(SvgPicture.resolvePaint(77 << 24, true, false, 0) == 77 << 24, "svg: untinted currentColor");

        // Any byte order and a sub-range of a larger buffer read identically.
        final ByteBuffer big = ByteBuffer.allocate(bytes.length + 8).order(ByteOrder.BIG_ENDIAN);
        big.position(4);
        big.put(bytes);
        final Recorder offset = new Recorder();
        c.that(SvgPicture.draw(big, 4, bytes.length, 100f, 100f, false, 0, offset), "svg: offset buffer draws");
        c.eq(offset.log.toString(), r.log.toString(), "svg: offset buffer stream");

        final float[] t = new float[3];
        c.that(SvgPicture.viewBoxTransform(10f, -4f, 20f, 10f, 100f, 30f, t) && t[0] == 3f && t[1] == -10f && t[2] == 12f,
                "svg: transform parity (wide)");
        c.that(SvgPicture.viewBoxTransform(10f, -4f, 20f, 10f, 40f, 400f, t) && t[0] == 2f && t[1] == -20f && t[2] == 198f,
                "svg: transform parity (tall)");
        c.that(!SvgPicture.viewBoxTransform(0f, 0f, 10f, 10f, 0f, 10f, t), "svg: empty target");
        c.that(!SvgPicture.viewBoxTransform(0f, 0f, 10f, 10f, Float.NaN, 10f, t), "svg: NaN target");

        implicitFigures(c);
        hostile(c, bytes);
    }

    private static void implicitFigures(Check c) {
        final ByteBuffer b = ByteBuffer.allocate(28 + 12 + 4 + 12 + 20 + 4 + 20).order(ByteOrder.LITTLE_ENDIAN);
        b.putInt(6).putInt(0).putInt(0).putFloat(0f).putFloat(0f).putFloat(10f).putFloat(10f);
        b.putInt(2).putFloat(5f).putFloat(5f);   // LineTo without MoveTo
        b.putInt(5);                             // Close
        b.putInt(2).putFloat(9f).putFloat(1f);   // LineTo after Close restarts at the figure start
        b.putInt(6).putInt(1).putInt(0xFF0000FF).putInt(0).putFloat(0f);
        b.putInt(5);                             // bare Close paints nothing
        b.putInt(6).putInt(1).putInt(0xFF0000FF).putInt(0).putFloat(0f);
        final Recorder r = new Recorder();
        c.that(SvgPicture.draw(b.array(), 10f, 10f, false, 0, r), "svg: implicit figures draw");
        c.eq(r.log.toString(), "MLZML|", "svg: implicit figure stream");
        c.that(r.lastMoveX == 0f && r.lastMoveY == 0f, "svg: implicit move at figure start");
    }

    private static void hostile(Check c, byte[] bytes) {
        final byte[] unknown = bytes.clone();
        unknown[28] = 77;
        final byte[] nan = bytes.clone();
        nan[34] = (byte) 0xC0;
        nan[35] = (byte) 0x7F;
        final byte[] trailing = java.util.Arrays.copyOf(bytes, bytes.length + 4);
        final byte[] zeroWidth = bytes.clone(); // viewBox width (word 5) = +0.0
        java.util.Arrays.fill(zeroWidth, 20, 24, (byte) 0);
        final byte[] negZeroHeight = bytes.clone(); // viewBox height (word 6) = -0.0
        java.util.Arrays.fill(negZeroHeight, 24, 28, (byte) 0);
        negZeroHeight[27] = (byte) 0x80;
        c.that(dev.nve.host.generated.NveSvgPicture.validate(zeroWidth)
                == dev.nve.host.generated.NveSvgPicture.Error.NON_POSITIVE_FLOAT, "svg: zero viewBox extent is NON_POSITIVE_FLOAT");
        final byte[][] cases = {new byte[0], java.util.Arrays.copyOf(bytes, bytes.length - 4), unknown, nan, trailing,
            zeroWidth, negZeroHeight, null};
        for (byte[] bad : cases) {
            final Recorder r = new Recorder();
            c.that(!SvgPicture.draw(bad, 10f, 10f, false, 0, r) && r.log.length() == 0, "svg: hostile payload draws nothing");
        }
        final Recorder r = new Recorder();
        c.that(!SvgPicture.draw(bytes, 0f, 10f, false, 0, r) && r.log.length() == 0, "svg: empty target draws nothing");
    }
}
