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
        float scaleX, scale, tx, ty;
        float lastMoveX = Float.NaN, lastMoveY = Float.NaN;

        @Override public void transform(float s, float x, float y) { scaleX = s; scale = s; tx = x; ty = y; }
        @Override public void transform(float sx, float sy, float x, float y) { scaleX = sx; scale = sy; tx = x; ty = y; }
        @Override public void moveTo(float x, float y) { log.append('M'); lastMoveX = x; lastMoveY = y; }
        @Override public void lineTo(float x, float y) { log.append('L'); }
        @Override public void quadTo(float cx, float cy, float x, float y) { log.append('Q'); }
        @Override public void cubicTo(float a, float b, float c, float d, float x, float y) { log.append('C'); }
        @Override public void close() { log.append('Z'); }
        @Override public void reset() { log.append('_'); }

        @Override
        public void paint(boolean fill, int fillArgb, boolean evenOdd, boolean stroke, int strokeArgb, float width,
                          int strokeCap, int strokeJoin) {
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
        assertTrue(wide.scaleX == 1f && wide.scale == 1f && wide.tx == 50f && wide.ty == 0f);

        final Recorder mirrored = new Recorder();
        assertTrue(SvgPicture.draw(bytes, 200f, 100f, false, 0, true, mirrored));
        assertTrue(mirrored.scaleX == -1f && mirrored.scale == 1f && mirrored.tx == 150f && mirrored.ty == 0f);

        final Recorder tinted = new Recorder();
        SvgPicture.draw(bytes, 100f, 100f, true, 0xCCC06020, tinted);
        assertEquals("FFFFF0000e-;FCC2060C0n-;-S7A2060C0@4.0;F99FF8000n-;FFFFF00FFn-;FFF00A0A0nSCC2060C0@2.0;",
                tinted.paints.toString());
        assertEquals(0x80112233, SvgPicture.argb(0x80332211));
        int roundCount = 0;
        try {
            for (String line : Files.readAllLines(fixturesDir().resolve("native_paint.expect"))) {
                if (!line.startsWith("round ")) continue;
                final String[] f = line.trim().split("\\s+");
                final int tintA = Integer.parseInt(f[1]);
                final int alpha = Integer.parseInt(f[2]);
                final int want = Integer.parseInt(f[3]);
                final int tint = 0x00C06020 | (tintA << 24);
                assertEquals(0x00C06020 | (want << 24), SvgPicture.resolvePaint(alpha << 24, true, true, tint));
                assertEquals(0xFF | (alpha << 24), SvgPicture.resolvePaint(0xFF | (alpha << 24), false, true, tint));
                roundCount++;
            }
        } catch (IOException e) {
            throw new IllegalStateException("svg expect fixture missing", e);
        }
        assertTrue(roundCount >= 9, "shared rounding vectors covered");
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

        // Strict generated flag validation + seenFlags tracking.
        final int[] seen = new int[1];
        assertEquals(null, NvSvgPicture.validate(bytes, seen));
        assertTrue((seen[0] & SvgPicture.PAINT_CURRENT_COLOR_MASK) != 0);
        final int[][] invalidPaints = {
            {1 << 5, 0, 0},
            {NvSvgPicture.PAINT_FILL_CURRENT_COLOR, 0, 0},
            {NvSvgPicture.PAINT_STROKE_CURRENT_COLOR, 0, 0},
            {0, 0xFF0000FF, 0},
            {0, 0, 0xFF0000FF},
            {NvSvgPicture.PAINT_FILL | NvSvgPicture.PAINT_FILL_CURRENT_COLOR, 0xFF000001, 0},
            {NvSvgPicture.PAINT_STROKE | NvSvgPicture.PAINT_STROKE_CURRENT_COLOR, 0, 0xFF010000},
        };
        for (int[] tc : invalidPaints) {
            final ByteBuffer p = ByteBuffer.allocate(28 + 20).order(ByteOrder.LITTLE_ENDIAN);
            p.putInt(1).putInt(0).putInt(0).putFloat(0f).putFloat(0f).putFloat(10f).putFloat(10f);
            p.putInt(NvSvgPicture.OP_PAINT_PATH).putInt(tc[0]).putInt(tc[1]).putInt(tc[2]).putFloat(1f);
            assertEquals(NvSvgPicture.Error.INVALID_FLAGS, NvSvgPicture.validate(p.array()));
        }
    }
}
