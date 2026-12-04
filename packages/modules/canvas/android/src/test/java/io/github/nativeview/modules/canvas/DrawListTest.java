package io.github.nativeview.modules.canvas;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.nativeview.host.Key64;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import org.junit.jupiter.api.Test;

/** {@link DrawList}: strict {@code FlatResource} validation, zero-copy streaming, and balanced clips. */
class DrawListTest {
    @Test
    void streamsEveryOpcodeFromAnOffsetSlice() {
        assertEquals(Key64.of("nv.res.draw_list"), DrawList.KIND);
        assertEquals(4, DrawList.HEADER_SIZE);
        final byte[] list = all8();
        assertEquals(44 * 4, list.length);
        for (ByteOrder order : new ByteOrder[] {ByteOrder.LITTLE_ENDIAN, ByteOrder.BIG_ENDIAN}) {
            final ByteBuffer padded = ByteBuffer.allocateDirect(list.length + 19).order(order);
            for (int i = 0; i < 11; i++) padded.put((byte) 0x55);
            padded.put(list);
            for (int i = 0; i < 8; i++) padded.put((byte) 0xAA);
            padded.position(3);
            final Log log = new Log();
            assertNull(DrawList.decode(padded, 11, list.length, log));
            assertEquals(3, padded.position());
            assertSame(order, padded.order());
            assertEquals(
                    "clear:-1|rect:4.0,8.0,40.0,20.0,-1|rrect:10.0,12.0,32.0,16.0,6.0,255|circle:50.0,30.0,8.0,255"
                            + "|line:2.0,4.0,60.0,44.0,2.5,255|clip:1.0,2.0,3.0,4.0|poly:3,3.0,255"
                            + "|pt0:6.0,40.0|pt1:30.0,15.0|pt2:60.0,35.0|polyEnd|restore",
                    String.join("|", log.ops));
        }
        final Log empty = new Log();
        assertNull(DrawList.decode(ByteBuffer.wrap(header(0)), 0, 4, empty));
        assertEquals(0, empty.ops.size());
    }

    @Test
    void rejectsMalformedLists() {
        final ByteBuffer small = ByteBuffer.allocate(32);
        assertEquals(DrawList.Error.TRUNCATED, DrawList.validate(small, Integer.MAX_VALUE - 4, 16));
        assertEquals(DrawList.Error.TRUNCATED, DrawList.validate(small, -1, 16));
        assertEquals(DrawList.Error.TRUNCATED, DrawList.validate(small, 0, -1));
        assertEquals(DrawList.Error.TRUNCATED, DrawList.validate(null, 0, 4));
        assertEquals(DrawList.Error.TRUNCATED, DrawList.validate((byte[]) null));
        assertEquals(DrawList.Error.TRUNCATED, DrawList.validate(new byte[0]));
        for (int n = 1; n < DrawList.HEADER_SIZE; n++) {
            assertEquals(DrawList.Error.TRUNCATED, DrawList.validate(new byte[n]));
        }
        final byte[] legacyMagic = "NV_DRAW1\u0001\u0000\u0000\u0000\u0000\u0000".getBytes(StandardCharsets.ISO_8859_1);
        assertEquals(DrawList.Error.OP_COUNT_EXCEEDS_LIMIT, DrawList.validate(legacyMagic));
        assertEquals(DrawList.Error.OP_COUNT_EXCEEDS_LIMIT, DrawList.validate(header(DrawList.MAX_DRAW_OPS + 1)));
        assertEquals(DrawList.Error.OP_COUNT_EXCEEDS_LIMIT, DrawList.validate(header(-1)));
        assertEquals(DrawList.Error.UNKNOWN_OPCODE, DrawList.validate(op(header(1), 99)));
        assertEquals(DrawList.Error.UNKNOWN_OPCODE, DrawList.validate(op(header(1), 0)));
        assertEquals(DrawList.Error.UNKNOWN_OPCODE, DrawList.validate(op(header(1), 9)));
        assertEquals(DrawList.Error.UNKNOWN_OPCODE, DrawList.validate(op(header(1), -1)));
        assertEquals(DrawList.Error.UNKNOWN_OPCODE,
                DrawList.validate(f(op(header(1), 0x0001_0000 | DrawList.OP_CLEAR), rgba(255))));
        assertEquals(DrawList.Error.NON_FINITE_FLOAT,
                DrawList.validate(f(op(header(1), DrawList.OP_FILL_RECT), Float.NaN, 0, 10, 10, 0)));
        assertEquals(DrawList.Error.NON_FINITE_FLOAT,
                DrawList.validate(f(op(header(1), DrawList.OP_FILL_ROUNDED_RECT), 0, 0, 10, 10, Float.NEGATIVE_INFINITY, 0)));
        assertEquals(DrawList.Error.NON_FINITE_FLOAT,
                DrawList.validate(f(op(header(1), DrawList.OP_FILL_CIRCLE), 1, Float.POSITIVE_INFINITY, 5, 0)));
        assertEquals(DrawList.Error.NON_FINITE_FLOAT,
                DrawList.validate(f(op(header(1), DrawList.OP_STROKE_LINE), 0, 0, 1, 1, Float.NaN, 0)));
        assertEquals(DrawList.Error.NON_FINITE_FLOAT,
                DrawList.validate(f(op(header(1), DrawList.OP_CLIP_RECT), 0, 0, Float.POSITIVE_INFINITY, 1)));
        assertEquals(DrawList.Error.NON_FINITE_FLOAT,
                DrawList.validate(f(op(header(1), DrawList.OP_STROKE_POLYLINE), Float.NaN, 0, 0)));
        assertEquals(DrawList.Error.NON_FINITE_FLOAT,
                DrawList.validate(f(op(header(1), DrawList.OP_STROKE_POLYLINE), 1, 0, Float.intBitsToFloat(1), 0, Float.NaN)));
        assertEquals(DrawList.Error.NEGATIVE_FLOAT,
                DrawList.validate(f(op(header(1), DrawList.OP_FILL_ROUNDED_RECT), 0, 0, 10, 10, -0.5f, 0)));
        assertEquals(DrawList.Error.NEGATIVE_FLOAT,
                DrawList.validate(f(op(header(1), DrawList.OP_FILL_CIRCLE), 1, 2, -1.0f, 0)));
        assertEquals(DrawList.Error.NEGATIVE_FLOAT,
                DrawList.validate(f(op(header(1), DrawList.OP_STROKE_LINE), 0, 0, 1, 1, -0.25f, 0)));
        assertEquals(DrawList.Error.NEGATIVE_FLOAT,
                DrawList.validate(f(op(header(1), DrawList.OP_STROKE_POLYLINE), -2.0f, 0, Float.intBitsToFloat(0))));
        assertNull(DrawList.validate(f(op(header(1), DrawList.OP_FILL_CIRCLE), 1, 2, -0.0f, 0)));
        assertNull(DrawList.validate(f(op(header(1), DrawList.OP_FILL_RECT), -1, -2, -3, -4, 0)));
        final byte[] badSecondOp = f(op(f(op(header(2), DrawList.OP_CLEAR), rgba(1)), DrawList.OP_FILL_CIRCLE), 0, 0, -1.0f, 0);
        final Log zeroCallbacks = new Log();
        assertEquals(DrawList.Error.NEGATIVE_FLOAT,
                DrawList.decode(ByteBuffer.wrap(badSecondOp), 0, badSecondOp.length, zeroCallbacks));
        assertTrue(zeroCallbacks.ops.isEmpty());
        assertEquals(DrawList.Error.POLYLINE_POINTS_EXCEEDS_LIMIT,
                DrawList.validate(f(op(header(1), DrawList.OP_STROKE_POLYLINE), 2, 0,
                        Float.intBitsToFloat(DrawList.MAX_POLYLINE_POINTS + 1))));
        assertEquals(DrawList.Error.POLYLINE_POINTS_EXCEEDS_LIMIT,
                DrawList.validate(f(op(header(1), DrawList.OP_STROKE_POLYLINE), 2, 0, Float.intBitsToFloat(-1))));
        final byte[] valid = all8();
        for (int cut = 1; cut < valid.length; cut++) {
            assertEquals(DrawList.Error.TRUNCATED, DrawList.validate(Arrays.copyOf(valid, cut)));
        }
        for (int extra = 1; extra <= 4; extra++) {
            assertEquals(DrawList.Error.TRAILING_BYTES, DrawList.validate(Arrays.copyOf(valid, valid.length + extra)));
            assertEquals(DrawList.Error.TRAILING_BYTES, DrawList.validate(Arrays.copyOf(header(0), 4 + extra)));
        }
        assertThrows(IllegalArgumentException.class,
                () -> DrawList.streamValidated(ByteBuffer.wrap(op(header(1), 99)), 0, new Log()));
    }

    @Test
    void balancesClips() {
        final byte[] list = clip(clip(op(op(header(4), DrawList.OP_RESTORE_CLIP), DrawList.OP_RESTORE_CLIP)));
        final Log log = new Log();
        assertNull(DrawList.decode(ByteBuffer.wrap(list), 0, list.length, log));
        assertEquals("clip:1.0,2.0,3.0,4.0|clip:1.0,2.0,3.0,4.0|restore|restore", String.join("|", log.ops));

        final Log throwing = new Log() {
            @Override
            public void onClipRect(float x, float y, float w, float h) {
                super.onClipRect(x, y, w, h);
                if (ops.size() == 2) throw new IllegalStateException("paint failed");
            }
        };
        assertThrows(IllegalStateException.class,
                () -> DrawList.decode(ByteBuffer.wrap(list), 0, list.length, throwing));
        assertEquals("clip:1.0,2.0,3.0,4.0|clip:1.0,2.0,3.0,4.0|restore|restore", String.join("|", throwing.ops));

        byte[] deep = header(DrawList.MAX_CLIP_DEPTH + 2 + 2 + 1 + 1);
        for (int i = 0; i < DrawList.MAX_CLIP_DEPTH + 2; i++) deep = clip(deep);
        deep = op(op(deep, DrawList.OP_RESTORE_CLIP), DrawList.OP_RESTORE_CLIP);
        deep = op(deep, DrawList.OP_CLEAR);
        deep = f(deep, rgba(1));
        deep = op(deep, DrawList.OP_RESTORE_CLIP);
        final Log deepLog = new Log();
        assertNull(DrawList.decode(ByteBuffer.wrap(deep), 0, deep.length, deepLog));
        assertEquals(DrawList.MAX_CLIP_DEPTH, deepLog.ops.indexOf("clear:1"));
        assertEquals(DrawList.MAX_CLIP_DEPTH * 2 + 1, deepLog.ops.size());

        byte[] overflowThrow = header(DrawList.MAX_CLIP_DEPTH + 2 + 1);
        for (int i = 0; i < DrawList.MAX_CLIP_DEPTH + 2; i++) overflowThrow = clip(overflowThrow);
        overflowThrow = f(op(overflowThrow, DrawList.OP_CLEAR), rgba(99));
        final Log overflowLog = new Log() {
            @Override
            public void onClear(int rgba) {
                super.onClear(rgba);
                throw new IllegalStateException("clear boom");
            }
        };
        final byte[] overflowBytes = overflowThrow;
        assertThrows(IllegalStateException.class,
                () -> DrawList.decode(ByteBuffer.wrap(overflowBytes), 0, overflowBytes.length, overflowLog));
        assertEquals(DrawList.MAX_CLIP_DEPTH + 1 + DrawList.MAX_CLIP_DEPTH, overflowLog.ops.size());
        assertEquals("clear:99", overflowLog.ops.get(DrawList.MAX_CLIP_DEPTH));
        int restoreCount = 0;
        for (int i = DrawList.MAX_CLIP_DEPTH + 1; i < overflowLog.ops.size(); i++) {
            if ("restore".equals(overflowLog.ops.get(i))) restoreCount++;
        }
        assertEquals(DrawList.MAX_CLIP_DEPTH, restoreCount);
    }

    private static byte[] header(int ops) {
        final ByteBuffer b = ByteBuffer.allocate(DrawList.HEADER_SIZE).order(ByteOrder.LITTLE_ENDIAN);
        b.putInt(ops);
        return b.array();
    }

    private static byte[] op(byte[] head, int opcode) {
        final ByteBuffer b = ByteBuffer.allocate(head.length + 4).order(ByteOrder.LITTLE_ENDIAN);
        b.put(head).putInt(opcode);
        return b.array();
    }

    private static byte[] f(byte[] head, float... values) {
        final ByteBuffer b = ByteBuffer.allocate(head.length + values.length * 4).order(ByteOrder.LITTLE_ENDIAN);
        b.put(head);
        for (float v : values) b.putInt(Float.floatToRawIntBits(v));
        return b.array();
    }

    private static byte[] clip(byte[] head) {
        return f(op(head, DrawList.OP_CLIP_RECT), 1, 2, 3, 4);
    }

    private static float rgba(int v) {
        return Float.intBitsToFloat(v);
    }

    private static byte[] all8() {
        byte[] b = header(8);
        b = f(op(b, DrawList.OP_CLEAR), rgba(-1));
        b = f(op(b, DrawList.OP_FILL_RECT), 4, 8, 40, 20, rgba(-1));
        b = f(op(b, DrawList.OP_FILL_ROUNDED_RECT), 10, 12, 32, 16, 6, rgba(255));
        b = f(op(b, DrawList.OP_FILL_CIRCLE), 50, 30, 8, rgba(255));
        b = f(op(b, DrawList.OP_STROKE_LINE), 2, 4, 60, 44, 2.5f, rgba(255));
        b = clip(b);
        b = f(op(b, DrawList.OP_STROKE_POLYLINE), 3, rgba(255), rgba(3), 6, 40, 30, 15, 60, 35);
        return op(b, DrawList.OP_RESTORE_CLIP);
    }

    private static class Log implements DrawList.Sink {
        final List<String> ops = new ArrayList<>();

        @Override public void onClear(int rgba) { ops.add("clear:" + rgba); }
        @Override public void onFillRect(float x, float y, float w, float h, int rgba) {
            ops.add("rect:" + x + "," + y + "," + w + "," + h + "," + rgba);
        }
        @Override public void onFillRoundedRect(float x, float y, float w, float h, float r, int rgba) {
            ops.add("rrect:" + x + "," + y + "," + w + "," + h + "," + r + "," + rgba);
        }
        @Override public void onFillCircle(float cx, float cy, float r, int rgba) {
            ops.add("circle:" + cx + "," + cy + "," + r + "," + rgba);
        }
        @Override public void onStrokeLine(float x0, float y0, float x1, float y1, float w, int rgba) {
            ops.add("line:" + x0 + "," + y0 + "," + x1 + "," + y1 + "," + w + "," + rgba);
        }
        @Override public void onStrokePolylineStart(int n, float w, int rgba) { ops.add("poly:" + n + "," + w + "," + rgba); }
        @Override public void onStrokePolylinePoint(int i, float x, float y) { ops.add("pt" + i + ":" + x + "," + y); }
        @Override public void onStrokePolylineEnd() { ops.add("polyEnd"); }
        @Override public void onClipRect(float x, float y, float w, float h) { ops.add("clip:" + x + "," + y + "," + w + "," + h); }
        @Override public void onRestoreClip() { ops.add("restore"); }
    }
}
