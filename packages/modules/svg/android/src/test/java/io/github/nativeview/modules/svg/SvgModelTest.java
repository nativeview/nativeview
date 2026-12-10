package io.github.nativeview.modules.svg;

import static org.junit.jupiter.api.Assertions.*;

import io.github.nativeview.host.PackedSceneBuilder;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.svg.generated.NvSvgPicture;
import io.github.nativeview.modules.svg.generated.NvSvgTables;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.List;
import org.junit.jupiter.api.Test;

final class SvgModelTest {

    static byte[] buildPicture(float vx, float vy, float vw, float vh, int opCount, int[] opWords) {
        final int totalWords = 7 + opWords.length;
        final ByteBuffer buf = ByteBuffer.allocate(totalWords * 4).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(0, opCount);
        buf.putFloat(12, vx);
        buf.putFloat(16, vy);
        buf.putFloat(20, vw);
        buf.putFloat(24, vh);
        for (int i = 0; i < opWords.length; i++) {
            buf.putInt(28 + i * 4, opWords[i]);
        }
        final byte[] bytes = buf.array();
        final long hash = Xxh64.hash(bytes, 12, bytes.length - 12, 0L);
        buf.putInt(4, (int) hash);
        buf.putInt(8, (int) (hash >>> 32));
        return bytes;
    }

    static int f(float v) {
        return Float.floatToRawIntBits(v);
    }

    static int rgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    @Test
    void decodesAllSixOpcodesAndCurrentColorResolution() {
        final int flags = SvgPicture.PAINT_FILL
                | SvgPicture.PAINT_FILL_CURRENT_COLOR
                | SvgPicture.PAINT_STROKE
                | SvgPicture.PAINT_EVEN_ODD;
        final int fillWord = 0x80 << 24; // currentColor at alpha 128
        final int strokeWord = rgba(10, 20, 30, 255);
        final int[] ops = new int[] {
            NvSvgPicture.OP_MOVE_TO, f(1f), f(2f),
            NvSvgPicture.OP_LINE_TO, f(10f), f(2f),
            NvSvgPicture.OP_QUAD_TO, f(12f), f(6f), f(10f), f(10f),
            NvSvgPicture.OP_CUBIC_TO, f(8f), f(12f), f(4f), f(12f), f(1f), f(10f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH, flags, fillWord, strokeWord, f(2.5f),
        };
        final byte[] raw = buildPicture(0f, 0f, 24f, 24f, 6, ops);
        final int tint = rgba(200, 100, 50, 200);
        final SvgModel model = SvgModel.decode(raw, true, tint, true);
        assertNotNull(model);
        assertEquals(new SvgModel.ViewBox(0f, 0f, 24f, 24f), model.viewBox());
        assertTrue(model.hasTint());
        assertEquals(tint, model.tintRgba());
        assertTrue(model.mirrorDirectional());
        assertEquals(1, model.shapes().size());

        final SvgModel.Shape shape = model.shapes().get(0);
        assertEquals(5, shape.commands().size());
        assertEquals(SvgModel.CommandKind.MOVE_TO, shape.commands().get(0).kind);
        assertEquals(SvgModel.CommandKind.LINE_TO, shape.commands().get(1).kind);
        assertEquals(SvgModel.CommandKind.QUAD_TO, shape.commands().get(2).kind);
        assertEquals(SvgModel.CommandKind.CUBIC_TO, shape.commands().get(3).kind);
        assertEquals(SvgModel.CommandKind.CLOSE, shape.commands().get(4).kind);
        assertEquals(SvgModel.FillRule.EVEN_ODD, shape.fillRule());
        assertEquals(2.5f, shape.strokeWidth());

        // currentColor resolves against tint: (200 * 128 + 127) / 255 = 100
        final int expectedFillRgba = rgba(200, 100, 50, 100);
        assertEquals(expectedFillRgba, shape.fill().resolveRgba(true, tint));
        assertEquals(Rgba.toArgb(expectedFillRgba), shape.fill().resolveArgb(true, tint));
        // Untinted currentColor resolves to black at its authored alpha.
        assertEquals(rgba(0, 0, 0, 128), shape.fill().resolveRgba(false, 0));
        // Fixed stroke color never changes with tint.
        assertEquals(strokeWord, shape.stroke().resolveRgba(true, tint));
    }

    @Test
    void rejectsForgedHashNonCanonicalFlagsAndDanglingCommands() {
        final int[] validOps = new int[] {
            NvSvgPicture.OP_MOVE_TO, f(0f), f(0f),
            NvSvgPicture.OP_LINE_TO, f(10f), f(10f),
            NvSvgPicture.OP_PAINT_PATH, SvgPicture.PAINT_FILL, rgba(255, 0, 0, 255), 0, f(0f),
        };
        final byte[] raw = buildPicture(0f, 0f, 24f, 24f, 3, validOps);
        assertNotNull(SvgModel.decode(raw, false, 0, false));

        // Forged content_hash
        final byte[] forged = raw.clone();
        forged[4] ^= 0x01;
        assertNull(SvgModel.decode(forged, false, 0, false));

        // Unknown paint flag bit
        final int[] unknownFlagOps = validOps.clone();
        unknownFlagOps[7] = SvgPicture.PAINT_FILL | (1 << 5);
        assertNull(SvgModel.decode(buildPicture(0f, 0f, 24f, 24f, 3, unknownFlagOps), false, 0, false));

        // Non-canonical absent stroke with non-zero stroke word
        final int[] dirtyAbsentStroke = validOps.clone();
        dirtyAbsentStroke[9] = 0x12345678;
        assertNull(SvgModel.decode(buildPicture(0f, 0f, 24f, 24f, 3, dirtyAbsentStroke), false, 0, false));

        // Non-canonical currentColor with non-zero RGB bits
        final int[] dirtyCurrentColor = validOps.clone();
        dirtyCurrentColor[7] = SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_CURRENT_COLOR;
        dirtyCurrentColor[8] = rgba(1, 0, 0, 255);
        assertNull(SvgModel.decode(buildPicture(0f, 0f, 24f, 24f, 3, dirtyCurrentColor), false, 0, false));

        // Dangling unpainted path command
        final int[] dangling = new int[] {
            NvSvgPicture.OP_MOVE_TO, f(0f), f(0f),
            NvSvgPicture.OP_LINE_TO, f(5f), f(5f),
        };
        assertNull(SvgModel.decode(buildPicture(0f, 0f, 24f, 24f, 2, dangling), false, 0, false));
    }

    @Test
    void enforcesMaxSvgOpBytesCap() {
        // Each OP_CLOSE is 1 word (4 bytes); OP_PAINT_PATH is 5 words (20 bytes).
        // 507 * 4 + 20 = 2048 bytes (exact cap).
        final List<Integer> words = new ArrayList<>();
        for (int i = 0; i < 507; i++) {
            words.add(NvSvgPicture.OP_CLOSE);
        }
        words.add(NvSvgPicture.OP_PAINT_PATH);
        words.add(SvgPicture.PAINT_FILL);
        words.add(rgba(0, 0, 0, 255));
        words.add(0);
        words.add(f(0f));

        final int[] exactOps = words.stream().mapToInt(Integer::intValue).toArray();
        final byte[] exact = buildPicture(0f, 0f, 24f, 24f, 508, exactOps);
        assertEquals(SvgModel.MAX_SVG_OP_BYTES, exact.length - NvSvgPicture.HEADER_SIZE);
        assertNotNull(SvgModel.decode(exact, false, 0, false));

        // Add one more OP_CLOSE (4 bytes) -> 2052 bytes > MAX_SVG_OP_BYTES.
        words.add(0, NvSvgPicture.OP_CLOSE);
        final int[] overOps = words.stream().mapToInt(Integer::intValue).toArray();
        final byte[] over = buildPicture(0f, 0f, 24f, 24f, 509, overOps);
        assertEquals(SvgModel.MAX_SVG_OP_BYTES + 4, over.length - NvSvgPicture.HEADER_SIZE);
        assertNull(SvgModel.decode(over, false, 0, false));
        // Higher explicit cap still decodes it.
        assertNotNull(SvgModel.decode(over, false, 0, false, 4096));
    }

    @Test
    void decodesFromSceneReaderAndTableReader() {
        final int[] ops = new int[] {
            NvSvgPicture.OP_MOVE_TO, f(2f), f(2f),
            NvSvgPicture.OP_LINE_TO, f(22f), f(22f),
            NvSvgPicture.OP_PAINT_PATH, SvgPicture.PAINT_STROKE | SvgPicture.PAINT_STROKE_CURRENT_COLOR, 0, 0xFF << 24, f(2f),
        };
        final byte[] raw = buildPicture(0f, 0f, 24f, 24f, 3, ops);
        final int tint = rgba(0, 122, 255, 255);

        final PackedSceneBuilder builder = new PackedSceneBuilder(4, 1L, 1);
        builder.node(2, 1, 0f, 0f, 24f, 24f);
        final PackedTable svgTable = builder.table(NvSvgTables.Svg.KEY, 0, NvSvgTables.Svg.WORDS, false);
        svgTable.set(2, NvSvgTables.Svg.PICTURE, 42);
        svgTable.set(2, NvSvgTables.Svg.TINT, tint);
        svgTable.set(2, NvSvgTables.Svg.MIRROR_DIRECTIONAL, true);

        final SceneReader reader = new SceneReader().attach(builder.header(), builder.slabs());
        final SvgModel model = SvgModel.decode(reader, 2, id -> id == 42 ? raw : null);
        assertNotNull(model);
        assertTrue(model.hasTint());
        assertEquals(tint, model.tintRgba());
        assertTrue(model.mirrorDirectional());
        assertEquals(1, model.shapes().size());

        // Missing node / missing resource return null safely.
        assertNull(SvgModel.decode(reader, 1, id -> raw));
        assertNull(SvgModel.decode(reader, 2, id -> null));

        // Zero-copy BufferResourceLookup with direct, non-zero-position, big-endian ByteBuffer.
        final int leadPad = 16;
        final ByteBuffer direct = ByteBuffer.allocateDirect(leadPad + raw.length + 8);
        direct.position(leadPad);
        direct.put(raw);
        direct.position(leadPad);
        direct.limit(leadPad + raw.length);
        direct.order(ByteOrder.BIG_ENDIAN);

        final TableReader table = reader.findTable(NvSvgTables.Svg.KEY);
        final SvgModel zeroCopy = SvgModel.decode(reader, table, 2, id -> id == 42 ? direct : null);
        assertNotNull(zeroCopy);
        assertEquals(model.contentHash(), zeroCopy.contentHash());
        assertEquals(model.viewBox(), zeroCopy.viewBox());
        assertEquals(model.shapes(), zeroCopy.shapes());
        assertEquals(leadPad, direct.position());
        assertEquals(leadPad + raw.length, direct.limit());
        assertEquals(ByteOrder.BIG_ENDIAN, direct.order());

        assertNull(SvgModel.decode(reader, table, 2, id -> null));
    }

    @Test
    void rejectsTruncatedTableWordsWithoutThrowing() {
        final int[] ops = new int[] {
            NvSvgPicture.OP_MOVE_TO, f(0f), f(0f),
            NvSvgPicture.OP_LINE_TO, f(10f), f(10f),
            NvSvgPicture.OP_PAINT_PATH, SvgPicture.PAINT_FILL, rgba(255, 0, 0, 255), 0, f(0f),
        };
        final byte[] raw = buildPicture(0f, 0f, 24f, 24f, 3, ops);

        for (int words : new int[] {1, NvSvgTables.Svg.WORDS - 1}) {
            final PackedSceneBuilder builder = new PackedSceneBuilder(4, 1L, 1);
            builder.node(2, 1, 0f, 0f, 24f, 24f);
            final PackedTable shortTable = builder.table(NvSvgTables.Svg.KEY, 0, words, false);
            shortTable.row(2);

            final SceneReader reader = new SceneReader().attach(builder.header(), builder.slabs());
            final TableReader table = reader.findTable(NvSvgTables.Svg.KEY);
            assertNotNull(table);
            assertNull(SvgModel.decode(reader, 2, id -> raw));
            assertNull(SvgModel.decode(reader, table, 2, id -> ByteBuffer.wrap(raw)));
        }
    }

    @Test
    void rejectsForgedHashAndOversizedPayloadBeforeParseAndEnforcesModelInvariants() {
        // Direct big-endian buffer with invalid opCount, NaN viewBox, unknown opcode, and forged hash.
        final ByteBuffer malformed = ByteBuffer.allocateDirect(NvSvgPicture.HEADER_SIZE + 8);
        malformed.order(ByteOrder.LITTLE_ENDIAN);
        malformed.putInt(0, Integer.MAX_VALUE); // absurd opCount
        malformed.putInt(4, 0xDEADBEEF);        // forged hash lo
        malformed.putInt(8, 0xCAFEBABE);        // forged hash hi
        malformed.putFloat(12, Float.NaN);      // invalid viewBox
        malformed.putFloat(16, Float.NaN);
        malformed.putFloat(20, -1f);
        malformed.putFloat(24, -1f);
        malformed.putInt(28, 999);              // unknown opcode
        malformed.order(ByteOrder.BIG_ENDIAN);
        malformed.position(4);
        assertNull(SvgModel.decode(malformed, 0, malformed.limit(), false, 0, false, SvgModel.MAX_SVG_OP_BYTES));
        assertEquals(4, malformed.position());
        assertEquals(ByteOrder.BIG_ENDIAN, malformed.order());

        // Oversized payload is rejected before hash/parse regardless of content.
        final ByteBuffer oversized = ByteBuffer.allocateDirect(NvSvgPicture.HEADER_SIZE + 64);
        assertNull(SvgModel.decode(oversized, 0, oversized.limit(), false, 0, false, 32));
        // Out-of-bounds offset/length & negative cap return null.
        assertNull(SvgModel.decode(oversized, -1, 28, false, 0, false, 64));
        assertNull(SvgModel.decode(oversized, 0, oversized.limit() + 4, false, 0, false, 128));
        assertNull(SvgModel.decode(oversized, 0, 28, false, 0, false, -1));

        // ViewBox and Shape constructor invariants reject non-finite / non-positive / negative values.
        assertThrows(IllegalArgumentException.class, () -> new SvgModel.ViewBox(Float.NaN, 0f, 10f, 10f));
        assertThrows(IllegalArgumentException.class, () -> new SvgModel.ViewBox(0f, Float.POSITIVE_INFINITY, 10f, 10f));
        assertThrows(IllegalArgumentException.class, () -> new SvgModel.ViewBox(0f, 0f, 0f, 10f));
        assertThrows(IllegalArgumentException.class, () -> new SvgModel.ViewBox(0f, 0f, 10f, -1f));
        assertThrows(IllegalArgumentException.class, () -> new SvgModel.Shape(List.of(), null, null, -0.5f, SvgModel.FillRule.NON_ZERO));
        assertThrows(IllegalArgumentException.class, () -> new SvgModel.Shape(List.of(), null, null, Float.NaN, SvgModel.FillRule.NON_ZERO));

        // Overflowing finite ViewBox fails aspectFitTransform cleanly.
        final SvgModel.ViewBox hugeVb = new SvgModel.ViewBox(1e38f, 1e38f, 1e-4f, 1e-4f);
        assertFalse(hugeVb.aspectFitTransform(48f, 48f, new float[3]));
    }

    @Test
    void decodesGradientPaintsAsGradientFallbackInsteadOfTransparentBlack() {
        final int fill0 = PictureBuilder.rgba(255, 64, 0, 255);
        final int fill1 = PictureBuilder.rgba(0, 64, 255, 255);
        final int stroke0 = PictureBuilder.rgba(0, 200, 100, 255);
        final int stroke1 = PictureBuilder.rgba(200, 0, 100, 255);
        final byte[] raw = new PictureBuilder(0f, 0f, 24f, 24f)
                .beginLinearGradient(SvgPicture.GRADIENT_SLOT_FILL, SvgPicture.SPREAD_PAD,
                        0f, 0f, 24f, 0f, 1f, 0f, 0f, 1f, 0f, 0f)
                .stop(0f, fill0)
                .stop(1f, fill1)
                .beginRadialGradient(SvgPicture.GRADIENT_SLOT_STROKE, SvgPicture.SPREAD_PAD,
                        12f, 12f, 10f, 12f, 12f, 0f, 1f, 0f, 0f, 1f, 0f, 0f)
                .stop(0f, stroke0)
                .stop(1f, stroke1)
                .rect(0f, 0f, 24f, 24f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT
                        | SvgPicture.PAINT_STROKE | SvgPicture.PAINT_STROKE_GRADIENT, 0, 0, 2f)
                // Second shape with gradient flag but no pending stops decodes fill as null (not fixed(0)).
                .rect(2f, 2f, 8f, 8f)
                .paintPath(SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_GRADIENT, 0, 0, 0f)
                .build();
        final SvgModel model = SvgModel.decode(raw, false, 0, false);
        assertNotNull(model);
        assertEquals(2, model.shapes().size());
        final SvgModel.Shape s0 = model.shapes().get(0);
        assertNotNull(s0.fill());
        assertTrue(s0.fill().isGradient());
        assertEquals(SvgModel.Paint.gradient(fill0), s0.fill());
        assertEquals(fill0, s0.fill().resolveRgba(false, 0));
        assertNotNull(s0.stroke());
        assertTrue(s0.stroke().isGradient());
        assertEquals(SvgModel.Paint.gradient(stroke0), s0.stroke());
        assertNull(model.shapes().get(1).fill());
    }
}
