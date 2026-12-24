package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

final class BoxBordersTest {
    private BoxBordersTest() {}

    private static ByteBuffer words(int... ws) {
        final ByteBuffer b = ByteBuffer.allocate(ws.length * 4).order(ByteOrder.LITTLE_ENDIAN);
        for (int w : ws) b.putInt(w);
        b.flip();
        return b;
    }

    private static int fbits(float f) {
        return Float.floatToRawIntBits(f);
    }

    static void run(Check c) {
        final int flags = (0x0B << NvRuntimeAbi.BOX_BORDERS_SIDE_WIDTH_SHIFT)
                | (0x0D << NvRuntimeAbi.BOX_BORDERS_SIDE_COLOR_SHIFT)
                | (0x0E << NvRuntimeAbi.BOX_BORDERS_SIDE_STYLE_SHIFT)
                | NvRuntimeAbi.BOX_BORDERS_FLAG_LOGICAL_INLINE
                | (NvTables.Values.BorderStyle.NONE << (NvRuntimeAbi.BOX_BORDERS_STYLE_BITS_SHIFT + 3))
                | (NvTables.Values.BorderStyle.DASHED << (NvRuntimeAbi.BOX_BORDERS_STYLE_BITS_SHIFT + 6))
                | (NvTables.Values.BorderStyle.DOTTED << (NvRuntimeAbi.BOX_BORDERS_STYLE_BITS_SHIFT + 9));
        final BoxBorders dec = BoxBorders.decode(words(
                flags,
                fbits(2f), fbits(3f), 0, fbits(6f),
                0xFF0000FF, 0, 0xFF00FF00, 0xFFFF0000));
        c.that(dec != null, "box_borders decodes valid per-side logical payload");
        if (dec != null) {
            final BoxBorders.Resolved res = new BoxBorders.Resolved();
            BoxBorders.resolve(1f, 0xFFFFFFFF, NvTables.Values.BorderStyle.SOLID, dec, false, res);
            c.that(res.widths[0] == 2f, "ltr top width");
            c.that(res.widths[1] == 0f, "ltr right suppressed");
            c.eq(res.styles[1], NvTables.Values.BorderStyle.NONE, "ltr right none");
            c.that(res.widths[2] == 1f, "ltr bottom inherited width");
            c.eq(res.styles[2], NvTables.Values.BorderStyle.DASHED, "ltr bottom dashed");
            c.that(res.widths[3] == 6f, "ltr left width");
            c.eq(res.styles[3], NvTables.Values.BorderStyle.DOTTED, "ltr left dotted");

            BoxBorders.resolve(1f, 0xFFFFFFFF, NvTables.Values.BorderStyle.SOLID, dec, true, res);
            c.that(res.widths[1] == 6f, "rtl inline-start swapped to physical right");
            c.eq(res.styles[1], NvTables.Values.BorderStyle.DOTTED, "rtl right dotted");
            c.that(res.widths[3] == 0f, "rtl inline-end swapped to physical left");
        }

        final int rFlags = NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH
                | NvRuntimeAbi.BOX_BORDERS_FLAG_RING_COLOR
                | NvRuntimeAbi.BOX_BORDERS_FLAG_RING_OFFSET_WIDTH
                | NvRuntimeAbi.BOX_BORDERS_FLAG_RING_OFFSET_COLOR
                | NvRuntimeAbi.BOX_BORDERS_FLAG_RING_INSET_SET
                | NvRuntimeAbi.BOX_BORDERS_FLAG_RING_INSET
                | NvRuntimeAbi.BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS;
        final BoxBorders ringDec = BoxBorders.decode(words(
                rFlags, fbits(3f), 0xFF3B82F6, fbits(2f), 0xFFFFFFFF, 0x007F007F, 0x007F007F, 0x00010000));
        final BoxBorders ringDec2 = BoxBorders.decode(words(
                rFlags, fbits(3f), 0xFF3B82F6, fbits(2f), 0xFFFFFFFF, 0x007F007F, 0x007F007F, 0x00010000));
        c.that(ringDec != null && ringDec.equals(ringDec2) && ringDec.hashCode() == ringDec2.hashCode(), "structural equality + hashCode");
        c.that(ringDec != null && !ringDec.equals(dec), "distinct BoxBorders not equal");
        if (ringDec != null) {
            final BoxBorders.Resolved res = new BoxBorders.Resolved();
            BoxBorders.resolve(0f, 0, NvTables.Values.BorderStyle.SOLID, ringDec, false, res);
            c.that(res.hasVisibleRing(), "ring visible");
            c.that(res.ringWidth == 3f, "ring width");
            c.eq(res.ringColor, 0xFF3B82F6, "ring color");
            c.that(res.ringOffsetWidth == 2f, "ring offset width");
            c.eq(res.ringOffsetColor, 0xFFFFFFFF, "ring offset color");
            c.that(res.ringInset, "ring inset");
            c.that(res.ringOutsetExtent() == 0f, "inset ring outset 0");
        }

        c.that(BoxBorders.decode(ByteBuffer.allocate(0)) == null, "reject empty");
        c.that(BoxBorders.decode(ByteBuffer.allocate(5)) == null, "reject unaligned");
        c.that(BoxBorders.decode(words(0)) == null, "reject no sections");
        c.that(BoxBorders.decode(words(NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH | NvRuntimeAbi.BOX_BORDERS_FLAG_RING_INSET, fbits(2f), 0, 0, 0)) == null, "reject inset without inset_set");
        c.that(BoxBorders.decode(words(NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH | NvRuntimeAbi.BOX_BORDERS_FLAG_LOGICAL_INLINE, fbits(2f), 0, 0, 0)) == null, "reject logical without sides");
        c.that(BoxBorders.decode(words((1 << NvRuntimeAbi.BOX_BORDERS_SIDE_STYLE_SHIFT) | (5 << NvRuntimeAbi.BOX_BORDERS_STYLE_BITS_SHIFT), 0, 0, 0, 0, 0, 0, 0, 0)) == null, "reject style > 4");
        c.that(BoxBorders.decode(words(NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH, fbits(Float.NaN), 0, 0, 0)) == null, "reject NaN width");
        c.that(BoxBorders.decode(words(NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH, fbits(-1f), 0, 0, 0)) == null, "reject negative width");
        c.that(BoxBorders.decode(words(NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH, 0x80000000, 0, 0, 0)) == null, "reject -0.0 width");
        c.that(BoxBorders.decode(words(NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH, fbits(2f), 0, 0, 0, 0)) == null, "reject trailing word");
        c.that(BoxBorders.decode(words(NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH | NvRuntimeAbi.BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2f), 0, 0, 0, 0x007F007F, 0x007F007F, 0x007F007F)) == null, "reject empty semantic section");
        c.that(BoxBorders.decode(words(NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH | NvRuntimeAbi.BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2f), 0, 0, 0, 0x007F007F, 0x007F007F, 0x007F0000)) == null, "reject orphan semantic slot role 0");
        c.that(BoxBorders.decode(words(NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH | NvRuntimeAbi.BOX_BORDERS_FLAG_RING_COLOR | NvRuntimeAbi.BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2f), 0xFF3B82F6, 0, 0, 0x007F007F, 0x007F007F, 0x007F0000 | NvRuntimeAbi.SEMANTIC_COLOR_COUNT)) == null, "reject out-of-range semantic role");
        c.that(BoxBorders.decode(words(NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH | NvRuntimeAbi.BOX_BORDERS_FLAG_RING_COLOR | NvRuntimeAbi.BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2f), 0xFF3B82F6, 0, 0, 0x007F007F, 0x007F007F, 0x007F8002)) == null, "reject upper byte without alpha flag");
        c.that(BoxBorders.decode(words(NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH | NvRuntimeAbi.BOX_BORDERS_FLAG_RING_COLOR | NvRuntimeAbi.BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2f), 0xFF3B82F6, 0, 0, 0x007F007F, 0x007F007F, 0x007F8082)) != null, "accept alpha-modulated semantic slot");
        final float[] dot = BoxBorders.dashPattern(NvTables.Values.BorderStyle.DOTTED, 4f);
        c.that(dot != null && Math.abs(dot[0] - 0.01f) < 1e-5f && Math.abs(dot[1] - 8f) < 1e-5f, "dotted dash pattern");
        c.that(Math.abs(BoxBorders.DOUBLE_BORDER_MIN_WIDTH - 1.5f) < 1e-5f, "double border min width");
    }
}
