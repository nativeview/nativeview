package io.github.nativeview.modules.svg;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.nativeview.modules.svg.generated.NvSvgPicture;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.Arrays;
import org.junit.jupiter.api.Test;

/**
 * {@link SvgPicture}: the shared cross-host fixture ({@code packages/modules/svg/tests/fixtures})
 * replayed onto a recording {@link SvgPicture.PathCanvas}.
 */
class SvgPictureTest {
    private static Path fixturesDir() {
        final String prop = System.getProperty("nv.svg.fixtures");
        if (prop != null) return Paths.get(prop);
        Path cur = Paths.get("").toAbsolutePath();
        while (cur != null) {
            final Path candidate = cur.resolve("packages/modules/svg/tests/fixtures");
            if (Files.isDirectory(candidate)) return candidate;
            final Path sibling = cur.resolve("tests/fixtures");
            if (Files.isDirectory(sibling)) return sibling;
            cur = cur.getParent();
        }
        return Paths.get("../tests/fixtures");
    }

    private static byte[] fixture() {
        final Path path = fixturesDir().resolve("native_paint.svgpic");
        try {
            return Files.readAllBytes(path);
        } catch (IOException e) {
            throw new IllegalStateException("svg fixture missing at " + path.toAbsolutePath(), e);
        }
    }

    private static final class Recorder implements SvgPicture.PathCanvas {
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

    @Test
    void replaysSharedFixtureWithExactTransformAndTint() {
        final byte[] bytes = fixture();
        final Recorder r = new Recorder();
        assertTrue(SvgPicture.draw(bytes, 100f, 100f, false, 0, r));
        assertEquals("MLLLZMLLLZ|MLLLZMLLLZ|ML|MQZ|MCZ|MLLZ_MLLLZ|", r.log.toString());
        assertEquals("FFFFF0000e-;FFF000000n-;-S99000000@4.0;F99FF8000n-;FFFFF00FFn-;FFF00A0A0nSFF000000@2.0;",
                r.paints.toString());
        assertTrue(r.scale == 1f && r.tx == 0f && r.ty == 0f);

        final Recorder wide = new Recorder();
        assertTrue(SvgPicture.draw(bytes, 200f, 100f, false, 0, wide));
        assertTrue(wide.scale == 1f && wide.tx == 50f && wide.ty == 0f);

        final Recorder tinted = new Recorder();
        SvgPicture.draw(bytes, 100f, 100f, true, 0xCCC06020, tinted);
        assertEquals("FFFFF0000e-;FCC2060C0n-;-S7A2060C0@4.0;F99FF8000n-;FFFFF00FFn-;FFF00A0A0nSCC2060C0@2.0;",
                tinted.paints.toString());
        assertEquals(0x80112233, SvgPicture.argb(0x80332211));
        final int[][] rounding = {{204, 153, 122}, {255, 153, 153}, {204, 255, 204}, {255, 0, 0}, {0, 255, 0},
            {128, 128, 64}, {128, 129, 65}, {3, 128, 2}, {254, 1, 1}};
        for (int[] v : rounding) {
            final int tint = 0x00C06020 | (v[0] << 24);
            assertEquals(0x00C06020 | (v[2] << 24), SvgPicture.resolvePaint(v[1] << 24, true, true, tint));
            assertEquals(0xFF | (v[1] << 24), SvgPicture.resolvePaint(0xFF | (v[1] << 24), false, true, tint));
        }
        assertEquals(77 << 24, SvgPicture.resolvePaint(77 << 24, true, false, 0));

        final ByteBuffer big = ByteBuffer.allocate(bytes.length + 8).order(ByteOrder.BIG_ENDIAN);
        big.position(4);
        big.put(bytes);
        final Recorder offset = new Recorder();
        assertTrue(SvgPicture.draw(big, 4, bytes.length, 100f, 100f, false, 0, offset));
        assertEquals(r.log.toString(), offset.log.toString());

        final float[] t = new float[3];
        assertTrue(SvgPicture.viewBoxTransform(10f, -4f, 20f, 10f, 100f, 30f, t));
        assertTrue(t[0] == 3f && t[1] == -10f && t[2] == 12f);
        assertTrue(SvgPicture.viewBoxTransform(10f, -4f, 20f, 10f, 40f, 400f, t));
        assertTrue(t[0] == 2f && t[1] == -20f && t[2] == 198f);
        assertFalse(SvgPicture.viewBoxTransform(0f, 0f, 10f, 10f, 0f, 10f, t));
        assertFalse(SvgPicture.viewBoxTransform(0f, 0f, 10f, 10f, Float.NaN, 10f, t));
    }

    @Test
    void handlesImplicitFiguresAndRejectsHostilePayloads() {
        final ByteBuffer b = ByteBuffer.allocate(28 + 12 + 4 + 12 + 20 + 4 + 20).order(ByteOrder.LITTLE_ENDIAN);
        b.putInt(6).putInt(0).putInt(0).putFloat(0f).putFloat(0f).putFloat(10f).putFloat(10f);
        b.putInt(2).putFloat(5f).putFloat(5f);
        b.putInt(5);
        b.putInt(2).putFloat(9f).putFloat(1f);
        b.putInt(6).putInt(1).putInt(0xFF0000FF).putInt(0).putFloat(0f);
        b.putInt(5);
        b.putInt(6).putInt(1).putInt(0xFF0000FF).putInt(0).putFloat(0f);
        final Recorder r = new Recorder();
        assertTrue(SvgPicture.draw(b.array(), 10f, 10f, false, 0, r));
        assertEquals("MLZML|", r.log.toString());
        assertTrue(r.lastMoveX == 0f && r.lastMoveY == 0f);

        final byte[] bytes = fixture();
        final byte[] unknown = bytes.clone();
        unknown[28] = 77;
        final byte[] nan = bytes.clone();
        nan[34] = (byte) 0xC0;
        nan[35] = (byte) 0x7F;
        final byte[] trailing = Arrays.copyOf(bytes, bytes.length + 4);
        final byte[] zeroWidth = bytes.clone();
        Arrays.fill(zeroWidth, 20, 24, (byte) 0);
        final byte[] negZeroHeight = bytes.clone();
        Arrays.fill(negZeroHeight, 24, 28, (byte) 0);
        negZeroHeight[27] = (byte) 0x80;
        assertEquals(NvSvgPicture.Error.NON_POSITIVE_FLOAT, NvSvgPicture.validate(zeroWidth));
        final byte[][] cases = {new byte[0], Arrays.copyOf(bytes, bytes.length - 4), unknown, nan, trailing,
            zeroWidth, negZeroHeight, null};
        for (byte[] bad : cases) {
            final Recorder rec = new Recorder();
            assertFalse(SvgPicture.draw(bad, 10f, 10f, false, 0, rec));
            assertEquals(0, rec.log.length());
        }
        final Recorder empty = new Recorder();
        assertFalse(SvgPicture.draw(bytes, 0f, 10f, false, 0, empty));
        assertEquals(0, empty.log.length());
    }
}
