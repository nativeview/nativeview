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

        // Trailing 3-word DashPattern decoding (dash-only + combined with ring & semantic slots).
        final int dashMeta = NvRuntimeAbi.STROKE_CAP_ROUND
                | (NvRuntimeAbi.DASH_ALIGN_EVEN << NvRuntimeAbi.BOX_BORDERS_DASH_ALIGN_SHIFT);
        final BoxBorders dashOnly = BoxBorders.decode(words(0, fbits(8f), fbits(4f), dashMeta));
        c.that(dashOnly != null && dashOnly.hasDash() && !dashOnly.hasSides() && !dashOnly.hasRing(),
                "decode dash-only box_borders");
        if (dashOnly != null) {
            c.that(dashOnly.dash.on == 8f && dashOnly.dash.off == 4f
                    && dashOnly.dash.cap == NvRuntimeAbi.STROKE_CAP_ROUND
                    && dashOnly.dash.align == NvRuntimeAbi.DASH_ALIGN_EVEN, "dash fields");
            final BoxBorders dashOnly2 = BoxBorders.decode(words(0, fbits(8f), fbits(4f), dashMeta));
            c.that(dashOnly.equals(dashOnly2) && dashOnly.hashCode() == dashOnly2.hashCode(), "dash equality");
            final BoxBorders diffDash = BoxBorders.decode(words(0, fbits(10f), fbits(4f), dashMeta));
            c.that(!dashOnly.equals(diffDash), "distinct dash not equal");
            final BoxBorders.Resolved res = new BoxBorders.Resolved();
            BoxBorders.resolve(2f, 0xFF000000, NvTables.Values.BorderStyle.DASHED, dashOnly, false, res);
            c.that(dashOnly.dash.equals(res.dash), "resolved propagates dash");
            c.that(Math.abs(res.uniformWidth() - 2f) < 1e-5f, "uniformWidth");
        }
        final BoxBorders ringSemDash = BoxBorders.decode(words(
                rFlags, fbits(3f), 0xFF3B82F6, fbits(2f), 0xFFFFFFFF,
                0x007F007F, 0x007F007F, 0x00010000,
                fbits(6f), fbits(3f), NvRuntimeAbi.STROKE_CAP_SQUARE));
        c.that(ringSemDash != null && ringSemDash.hasRing() && ringSemDash.hasDash()
                && ringSemDash.dash.cap == NvRuntimeAbi.STROKE_CAP_SQUARE, "ring + semantic + dash");

        // Malformed dash payloads rejected.
        c.that(BoxBorders.decode(words(0, 0x80000000, fbits(4f), 0)) == null, "reject -0.0 dash on");
        c.that(BoxBorders.decode(words(0, fbits(4f), 0x80000000, 0)) == null, "reject -0.0 dash off");
        c.that(BoxBorders.decode(words(0, fbits(0f), fbits(0f), 0)) == null, "reject zero dash period");
        c.that(BoxBorders.decode(words(0, fbits(4f), fbits(4f), 3)) == null, "reject cap > 2");
        c.that(BoxBorders.decode(words(0, fbits(4f), fbits(4f), 1 << 3)) == null, "reject unknown dash meta bit");

        // resolveDashPattern period invariant, cap compensation, even wrap, and rrectPerimeter.
        c.that(BoxBorders.resolveDashPattern(NvTables.Values.BorderStyle.SOLID, 2f, 400f, null) == null, "solid -> null");
        final BoxBorders.ResolvedDash roundEven = BoxBorders.resolveDashPattern(
                NvTables.Values.BorderStyle.DASHED, 2f, 200f,
                new BoxBorders.DashPattern(10f, 6f, NvRuntimeAbi.STROKE_CAP_ROUND, NvRuntimeAbi.DASH_ALIGN_EVEN));
        c.that(roundEven != null && roundEven.cap == NvRuntimeAbi.STROKE_CAP_ROUND, "round even resolved");
        if (roundEven != null) {
            final float p = roundEven.on + roundEven.off;
            c.that(Math.abs(200f / p - Math.round(200f / p)) < 1e-4f, "even divides perimeter");
            c.that(Math.abs(roundEven.on - (10f * (p / 16f) - 2f)) < 1e-4f, "round cap compensation preserves period");
        }
        final BoxBorders.ResolvedDash shortRound = BoxBorders.resolveDashPattern(
                NvTables.Values.BorderStyle.DASHED, 4f, 200f,
                new BoxBorders.DashPattern(2f, 6f, NvRuntimeAbi.STROKE_CAP_ROUND, NvRuntimeAbi.DASH_ALIGN_RAW));
        c.that(shortRound != null && shortRound.on == 0f && Math.abs(shortRound.off - 8f) < 1e-4f,
                "short round clamps on to 0 preserving period");
        c.that(BoxBorders.resolveDashPattern(
                NvTables.Values.BorderStyle.DASHED, 2f, 200f,
                new BoxBorders.DashPattern(8f, 0f, NvRuntimeAbi.STROKE_CAP_BUTT, NvRuntimeAbi.DASH_ALIGN_RAW)) == null,
                "zero off -> null solid");
        final BoxBorders.ResolvedDash clamped = BoxBorders.resolveDashPattern(
                NvTables.Values.BorderStyle.DASHED, 2f, 200f,
                new BoxBorders.DashPattern(10f, 6f, 99, -1));
        c.that(clamped != null && clamped.cap == NvRuntimeAbi.STROKE_CAP_BUTT
                && Math.abs(clamped.on - 10f) < 1e-4f && Math.abs(clamped.off - 6f) < 1e-4f,
                "invalid cap/align defensively clamped to butt/raw");

        c.that(Math.abs(BoxBorders.rrectPerimeter(100f, 50f, 0f, false) - 300f) < 1e-3f, "sharp rect perimeter");
        c.that(Math.abs(BoxBorders.rrectPerimeter(100f, 100f, 50f, false) - (float) (100.0 * Math.PI)) < 1e-2f,
                "circle perimeter");
        final float circ16 = BoxBorders.rrectPerimeter(120f, 80f, 16f, false);
        final float cont16 = BoxBorders.rrectPerimeter(120f, 80f, 16f, true);
        c.that(cont16 > circ16 - 5.0f && cont16 < 400.0f, "continuous squircle perimeter near circular and below sharp rect");
        c.that(BoxBorders.rrectPerimeter(0f, 50f, 10f, false) == 0f, "degenerate perimeter 0");
    }
}
