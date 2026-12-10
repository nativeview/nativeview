package io.github.nativeview.modules.svg;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.nativeview.modules.svg.generated.NvSvgPicture;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import org.junit.jupiter.api.Test;

/**
 * {@link SvgPicture}: the shared cross-host fixture ({@code packages/modules/svg/tests/fixtures})
 * and Figma illustration op-stream replayed onto a recording {@link SvgPicture.PathCanvas}.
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

    private static final class PaintCall {
        final boolean fill;
        final int fillArgb;
        final SvgPicture.Gradient fillGradient;
        final boolean evenOdd;
        final boolean stroke;
        final int strokeArgb;
        final SvgPicture.Gradient strokeGradient;
        final float strokeWidth;
        final int strokeCap;
        final int strokeJoin;
        final SvgPicture.StrokeDash strokeDash;

        PaintCall(
                boolean fill, int fillArgb, SvgPicture.Gradient fillGradient, boolean evenOdd,
                boolean stroke, int strokeArgb, SvgPicture.Gradient strokeGradient,
                float strokeWidth, int strokeCap, int strokeJoin, SvgPicture.StrokeDash strokeDash) {
            this.fill = fill;
            this.fillArgb = fillArgb;
            this.fillGradient = fillGradient;
            this.evenOdd = evenOdd;
            this.stroke = stroke;
            this.strokeArgb = strokeArgb;
            this.strokeGradient = strokeGradient;
            this.strokeWidth = strokeWidth;
            this.strokeCap = strokeCap;
            this.strokeJoin = strokeJoin;
            this.strokeDash = strokeDash;
        }
    }

    private static class Recorder implements SvgPicture.PathCanvas {
        final StringBuilder log = new StringBuilder();
        final StringBuilder paints = new StringBuilder();
        final List<PaintCall> calls = new ArrayList<>();
        final List<String> scopes = new ArrayList<>();
        final List<SvgPicture.LayerSpec> pushedLayers = new ArrayList<>();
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
        public void paint(
                boolean fill, int fillArgb, SvgPicture.Gradient fillGradient, boolean evenOdd,
                boolean stroke, int strokeArgb, SvgPicture.Gradient strokeGradient, float width,
                int strokeCap, int strokeJoin, SvgPicture.StrokeDash strokeDash) {
            log.append('|');
            calls.add(new PaintCall(fill, fillArgb, fillGradient, evenOdd, stroke, strokeArgb,
                    strokeGradient, width, strokeCap, strokeJoin, strokeDash));
            paints.append(fill
                    ? (fillGradient != null ? "FG" : String.format("F%08X%s", fillArgb, evenOdd ? "e" : "n"))
                    : "-")
                    .append(stroke
                            ? (strokeGradient != null ? String.format("SG@%s", width) : String.format("S%08X@%s", strokeArgb, width))
                            : "-")
                    .append(';');
        }

        @Override
        public void pushClip(boolean evenOdd) {
            log.append(evenOdd ? '[' : '(');
            scopes.add(evenOdd ? "pushClip:eo" : "pushClip:nz");
        }

        @Override
        public void popClip() {
            log.append(')');
            scopes.add("popClip");
        }

        @Override
        public void pushLayer(SvgPicture.LayerSpec spec) {
            log.append('{');
            scopes.add("pushLayer");
            pushedLayers.add(spec);
        }

        @Override
        public void popLayer() {
            log.append('}');
            scopes.add("popLayer");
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

    @Test
    void replaysGradientsDashesClipsLayersWithStateIsolationAndUnwind() {
        final byte[] bytes = new PictureBuilder(0f, 0f, 100f, 100f)
                // Nested layer + nonzero & evenodd clips
                .pushLayer(0.6f, 2.5f, 3f, 4f, 1.5f, PictureBuilder.rgba(10, 20, 30, 200))
                .rect(10f, 10f, 80f, 80f)
                .pushClip(false)
                .rect(20f, 20f, 60f, 60f)
                .pushClip(true)
                // Shape 1: linear fill gradient + radial stroke gradient + stroke dash
                .beginLinearGradient(
                        SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_REFLECT,
                        0f, 0f, 100f, 0f,
                        0f, 1f, -1f, 0f, 100f, 0f)
                .stop(0f, PictureBuilder.rgba(255, 0, 0, 255))
                .stop(0.5f, PictureBuilder.rgba(0, 255, 0, 128))
                .stop(1f, PictureBuilder.rgba(0, 0, 255, 255))
                .beginRadialGradient(
                        SvgPicture.GRADIENT_SLOT_STROKE, SvgPicture.SPREAD_REPEAT,
                        50f, 50f, 40f, 35f, 45f, 5f,
                        1f, 0f, 0f, 1f, 0f, 0f)
                .stop(0f, PictureBuilder.rgba(255, 255, 0, 255))
                .stop(1f, PictureBuilder.rgba(0, 255, 255, 255))
                .dashPair(8f, 4f)
                .dashPair(2f, 4f)
                .dashOffset(3.5f)
                .rect(15f, 15f, 70f, 70f)
                .paintPath(
                        SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT
                                | SvgPicture.PAINT_STROKE | SvgPicture.PAINT_STROKE_GRADIENT,
                        0, 0, 4f)
                // Shape 2: plain solid fill + solid stroke (verifies zero state leakage)
                .rect(0f, 0f, 10f, 10f)
                .paintPath(
                        SvgPicture.PAINT_FILL | SvgPicture.PAINT_STROKE,
                        PictureBuilder.rgba(10, 20, 30, 255),
                        PictureBuilder.rgba(40, 50, 60, 255),
                        2f)
                .popClip()
                .popClip()
                .popLayer()
                .build();

        final Recorder r = new Recorder();
        assertTrue(SvgPicture.draw(bytes, 100f, 100f, false, 0, r));
        assertEquals(2, r.calls.size());

        // Verify Shape 1 gradients + dash
        final PaintCall c1 = r.calls.get(0);
        assertTrue(c1.fill);
        assertNotNull(c1.fillGradient);
        assertEquals(SvgPicture.Gradient.Kind.LINEAR, c1.fillGradient.kind);
        assertEquals(SvgPicture.SPREAD_REFLECT, c1.fillGradient.spread);
        assertEquals(3, c1.fillGradient.stopCount);
        assertArrayEquals(new float[] {0f, 1f, -1f, 0f, 100f, 0f}, c1.fillGradient.transform, 1e-6f);
        assertArrayEquals(new float[] {0f, 0.5f, 1f}, c1.fillGradient.offsets, 1e-6f);
        assertArrayEquals(new int[] {0xFFFF0000, 0x8000FF00, 0xFF0000FF}, c1.fillGradient.argbColors);

        assertTrue(c1.stroke);
        assertNotNull(c1.strokeGradient);
        assertEquals(SvgPicture.Gradient.Kind.RADIAL, c1.strokeGradient.kind);
        assertEquals(SvgPicture.SPREAD_REPEAT, c1.strokeGradient.spread);
        assertEquals(50f, c1.strokeGradient.cx);
        assertEquals(40f, c1.strokeGradient.r);
        assertEquals(35f, c1.strokeGradient.fx);
        assertEquals(45f, c1.strokeGradient.fy);
        assertEquals(5f, c1.strokeGradient.fr);
        assertNotNull(c1.strokeDash);
        assertEquals(4, c1.strokeDash.count);
        assertArrayEquals(new float[] {8f, 4f, 2f, 4f}, c1.strokeDash.intervals, 1e-6f);
        assertEquals(3.5f, c1.strokeDash.offset);

        // Verify Shape 2 isolation
        final PaintCall c2 = r.calls.get(1);
        assertNull(c2.fillGradient);
        assertNull(c2.strokeGradient);
        assertNull(c2.strokeDash);
        assertEquals(0xFF0A141E, c2.fillArgb);
        assertEquals(0xFF28323C, c2.strokeArgb);

        // Verify scopes & LayerSpec
        assertEquals(List.of("pushLayer", "pushClip:nz", "pushClip:eo", "popClip", "popClip", "popLayer"), r.scopes);
        assertEquals(1, r.pushedLayers.size());
        final SvgPicture.LayerSpec layer = r.pushedLayers.get(0);
        assertEquals(0.6f, layer.opacity, 1e-6f);
        assertEquals(2.5f, layer.blurSigma, 1e-6f);
        assertEquals(3f, layer.shadowDx, 1e-6f);
        assertEquals(4f, layer.shadowDy, 1e-6f);
        assertEquals(1.5f, layer.shadowSigma, 1e-6f);
        assertEquals(0xC80A141E, layer.shadowArgb);

        // Verify unclosed clip & layer scopes are automatically unwound in LIFO order
        final byte[] unclosed = new PictureBuilder(0f, 0f, 100f, 100f)
                .pushLayer(0.5f, 0f, 0f, 0f, 0f, 0)
                .rect(0f, 0f, 50f, 50f)
                .pushClip(true)
                .rect(0f, 0f, 50f, 50f)
                .paintPath(SvgPicture.PAINT_FILL, PictureBuilder.rgba(255, 0, 0, 255), 0, 0f)
                .build();
        final Recorder unwound = new Recorder();
        assertTrue(SvgPicture.draw(unclosed, 100f, 100f, false, 0, unwound));
        assertEquals(List.of("pushLayer", "pushClip:eo", "popClip", "popLayer"), unwound.scopes);
    }

    @Test
    void protectsActiveScopesOnScopeOverflowAndClampsMonotonicStops() {
        final PictureBuilder b = new PictureBuilder(0f, 0f, 100f, 100f);
        for (int i = 0; i < SvgPicture.MAX_SCOPE_DEPTH + 3; i++) {
            b.pushLayer(0.9f, 0f, 0f, 0f, 0f, 0);
        }
        b.rect(0f, 0f, 50f, 50f).pushClip(false).popClip();
        for (int i = 0; i < 3; i++) b.popLayer();
        b.beginLinearGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                        0f, 0f, 100f, 0f, 1f, 0f, 0f, 1f, 0f, 0f)
                .stop(0.0f, PictureBuilder.rgba(255, 0, 0, 255))
                .stop(0.8f, PictureBuilder.rgba(0, 255, 0, 255))
                .stop(0.3f, PictureBuilder.rgba(0, 0, 255, 255))
                .stop(1.5f, PictureBuilder.rgba(255, 255, 255, 255))
                .rect(10f, 10f, 20f, 20f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT, 0, 0, 0f)
                .popLayer();

        final int[] popsAtPaint = new int[] {-1};
        final Recorder r = new Recorder() {
            @Override
            public void paint(
                    boolean fill, int fillArgb, SvgPicture.Gradient fillGradient, boolean evenOdd,
                    boolean stroke, int strokeArgb, SvgPicture.Gradient strokeGradient, float width,
                    int strokeCap, int strokeJoin, SvgPicture.StrokeDash strokeDash) {
                popsAtPaint[0] = (int) scopes.stream().filter("popLayer"::equals).count();
                super.paint(fill, fillArgb, fillGradient, evenOdd, stroke, strokeArgb, strokeGradient,
                        width, strokeCap, strokeJoin, strokeDash);
            }
        };
        assertTrue(SvgPicture.draw(b.build(), 100f, 100f, false, 0, r));
        assertEquals(0, popsAtPaint[0], "overflow pops must never pop active outer layers");
        assertEquals(SvgPicture.MAX_SCOPE_DEPTH, r.pushedLayers.size());
        assertEquals(SvgPicture.MAX_SCOPE_DEPTH, r.scopes.stream().filter("popLayer"::equals).count());
        assertEquals(0, r.scopes.stream().filter(s -> s.startsWith("pushClip") || s.equals("popClip")).count());
        assertEquals(1, r.calls.size());
        assertArrayEquals(new float[] {0f, 0.8f, 0.8f, 1f}, r.calls.get(0).fillGradient.offsets, 1e-6f);
    }
}
