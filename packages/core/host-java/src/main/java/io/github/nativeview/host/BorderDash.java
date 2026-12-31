package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;

/**
 * Package-private wire codec helpers, dash pattern resolution, and rounded-rectangle perimeter
 * quadrature helpers forwarded from {@link BoxBorders}.
 */
final class BorderDash {
    private static final int NEG_ZERO_BITS = 0x80000000;
    private static final float[] GL5_NODES = {
            0.04691008f, 0.23076534f, 0.5f, 0.76923466f, 0.95308992f
    };
    private static final float[] GL5_WEIGHTS = {
            0.11846344f, 0.23931434f, 0.28444444f, 0.23931434f, 0.11846344f
    };

    private BorderDash() {}

    private static float cleanNonNeg(float v) {
        return (Float.isFinite(v) && v > 0f) ? v : 0f;
    }

    static boolean validateSemanticSlots(ByteBuffer b, int base, int cursor, int sc, int flags) {
        final int s0 = b.getInt(base + cursor * 4);
        final int s1 = b.getInt(base + (cursor + 1) * 4);
        final int s2 = b.getInt(base + (cursor + 2) * 4);
        final int[] slots = {
                s0 & 0xFFFF, (s0 >>> 16) & 0xFFFF,
                s1 & 0xFFFF, (s1 >>> 16) & 0xFFFF,
                s2 & 0xFFFF, (s2 >>> 16) & 0xFFFF,
        };
        final boolean[] present = {
                (sc & 1) != 0, (sc & 2) != 0, (sc & 4) != 0, (sc & 8) != 0,
                (flags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_COLOR) != 0,
                (flags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_OFFSET_COLOR) != 0,
        };
        boolean anyBound = false;
        for (int i = 0; i < 6; i++) {
            final int raw = slots[i];
            if (raw == NvRuntimeAbi.SEMANTIC_SLOT_NONE_RAW) continue;
            if (!present[i]) return false;
            if ((raw & NvRuntimeAbi.SEMANTIC_SLOT_ROLE_MASK) >= NvRuntimeAbi.SEMANTIC_COLOR_COUNT) return false;
            if ((raw & NvRuntimeAbi.SEMANTIC_SLOT_ALPHA_FLAG) == 0 && (raw >>> 8) != 0) return false;
            anyBound = true;
        }
        return anyBound;
    }

    static BoxBorders.DashPattern decodeDash(ByteBuffer b, int base, int cursor) {
        final int rawOn = b.getInt(base + cursor * 4);
        final int rawOff = b.getInt(base + (cursor + 1) * 4);
        final int meta = b.getInt(base + (cursor + 2) * 4);
        if (rawOn == NEG_ZERO_BITS || rawOff == NEG_ZERO_BITS) return null;
        final float on = Float.intBitsToFloat(rawOn);
        final float off = Float.intBitsToFloat(rawOff);
        if (!Float.isFinite(on) || on < 0f || !Float.isFinite(off) || off < 0f) return null;
        final float period = on + off;
        if (!Float.isFinite(period) || period <= 0f) return null;
        final int usedMask = NvRuntimeAbi.BOX_BORDERS_DASH_CAP_MASK
                | (NvRuntimeAbi.BOX_BORDERS_DASH_ALIGN_MASK << NvRuntimeAbi.BOX_BORDERS_DASH_ALIGN_SHIFT);
        if ((meta & ~usedMask) != 0) return null;
        final int cap = meta & NvRuntimeAbi.BOX_BORDERS_DASH_CAP_MASK;
        final int align = (meta >>> NvRuntimeAbi.BOX_BORDERS_DASH_ALIGN_SHIFT)
                & NvRuntimeAbi.BOX_BORDERS_DASH_ALIGN_MASK;
        if (cap > NvRuntimeAbi.STROKE_CAP_MAX || align > NvRuntimeAbi.DASH_ALIGN_MAX) return null;
        return new BoxBorders.DashPattern(on, off, cap, align);
    }

    static BoxBorders.EdgeStripe decodeStripe(ByteBuffer b, int base, int cursor) {
        final int rgba = b.getInt(base + cursor * 4);
        final int meta = b.getInt(base + (cursor + 1) * 4);
        if ((meta & ~NvRuntimeAbi.BOX_BORDERS_STRIPE_USED_MASK) != 0) return null;
        final int side = (meta >>> NvRuntimeAbi.BOX_BORDERS_STRIPE_SIDE_SHIFT)
                & NvRuntimeAbi.BOX_BORDERS_STRIPE_SIDE_MASK;
        if (side > NvRuntimeAbi.EDGE_STRIPE_SIDE_MAX) return null;
        final int sem = (meta >>> NvRuntimeAbi.BOX_BORDERS_STRIPE_SEM_SHIFT)
                & NvRuntimeAbi.BOX_BORDERS_STRIPE_SEM_MASK;
        if (sem != NvRuntimeAbi.BOX_BORDERS_STRIPE_SEM_NONE
                && sem >= NvRuntimeAbi.SEMANTIC_COLOR_COUNT) return null;
        final int wh = (meta >>> NvRuntimeAbi.BOX_BORDERS_STRIPE_WIDTH_SHIFT)
                & NvRuntimeAbi.BOX_BORDERS_STRIPE_WIDTH_MASK;
        if (wh == 0) return null;
        return new BoxBorders.EdgeStripe(side, sem, ((float) wh) / 100.0f, rgba);
    }

    static BoxBorders.ResolvedDash resolveDashPattern(
            int borderStyle, float strokeWidth, float perimeterPx, BoxBorders.DashPattern pattern) {
        if (!Float.isFinite(strokeWidth) || strokeWidth <= 0f) return null;
        if (borderStyle != NvTables.Values.BorderStyle.DASHED
                && borderStyle != NvTables.Values.BorderStyle.DOTTED) {
            return null;
        }
        float vOn, vOff;
        final int cap, align;
        if (pattern != null) {
            vOn = cleanNonNeg(pattern.on);
            vOff = cleanNonNeg(pattern.off);
            cap = (pattern.cap >= 0 && pattern.cap <= NvRuntimeAbi.STROKE_CAP_MAX)
                    ? pattern.cap : NvRuntimeAbi.STROKE_CAP_BUTT;
            align = (pattern.align >= 0 && pattern.align <= NvRuntimeAbi.DASH_ALIGN_MAX)
                    ? pattern.align : NvRuntimeAbi.DASH_ALIGN_RAW;
        } else if (borderStyle == NvTables.Values.BorderStyle.DASHED) {
            vOn = Math.max(strokeWidth * 3f, 3f);
            vOff = Math.max(strokeWidth * 2f, 2f);
            cap = NvRuntimeAbi.STROKE_CAP_BUTT;
            align = NvRuntimeAbi.DASH_ALIGN_RAW;
        } else {
            final float step = Math.max(strokeWidth * 2f, 2f);
            vOn = strokeWidth;
            vOff = Math.max(step - strokeWidth, strokeWidth);
            cap = NvRuntimeAbi.STROKE_CAP_ROUND;
            align = NvRuntimeAbi.DASH_ALIGN_RAW;
        }
        if (vOff <= 0f) return null;
        final float rawPeriod = vOn + vOff;
        if (!Float.isFinite(rawPeriod) || rawPeriod <= 0f) return null;

        if (align == NvRuntimeAbi.DASH_ALIGN_EVEN && Float.isFinite(perimeterPx) && perimeterPx > 0f) {
            final float count = Math.max(1f, (float) Math.floor((perimeterPx / rawPeriod) + 0.5));
            if (Float.isFinite(count) && count > 0f) {
                final float targetPeriod = perimeterPx / count;
                if (Float.isFinite(targetPeriod) && targetPeriod > 0f) {
                    final float scale = targetPeriod / rawPeriod;
                    vOn *= scale;
                    vOff *= scale;
                }
            }
        }
        final float period = vOn + vOff;
        if (!Float.isFinite(period) || period <= 0f) return null;
        final float on, off;
        if (cap == NvRuntimeAbi.STROKE_CAP_BUTT) {
            on = vOn;
            off = vOff;
        } else {
            on = Math.max(vOn - strokeWidth, 0f);
            off = Math.max(period - on, 0f);
        }
        if (!Float.isFinite(on) || !Float.isFinite(off) || off <= 0f) return null;
        return new BoxBorders.ResolvedDash(on, off, cap);
    }

    private static final class PerimeterSink implements ClipGeometry.PathSink {
        float sx, sy, cx, cy, total;
        boolean open;

        void reset() { sx = sy = cx = cy = total = 0f; open = false; }

        @Override public void moveTo(float x, float y) { sx = cx = x; sy = cy = y; open = true; }
        @Override public void lineTo(float x, float y) {
            total += (float) Math.hypot(x - cx, y - cy);
            cx = x; cy = y;
        }
        @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) {
            total += cubicArcLength(cx, cy, c1x, c1y, c2x, c2y, x, y);
            cx = x; cy = y;
        }
        @Override public void close() {
            if (open) { total += (float) Math.hypot(sx - cx, sy - cy); cx = sx; cy = sy; open = false; }
        }
    }

    private static final ThreadLocal<PerimeterSink> PERIMETER_SINK = ThreadLocal.withInitial(PerimeterSink::new);

    static float rrectPerimeter(float w, float h, float r, boolean continuous) {
        if (!Float.isFinite(w) || !Float.isFinite(h) || w <= 0f || h <= 0f) return 0f;
        final float maxP = Math.min(0.5f * w, 0.5f * h);
        final float cr = (Float.isFinite(r) && r > 0f) ? Math.min(r, maxP) : 0f;
        if (cr <= 0f) return 2f * (w + h);
        if (!continuous) return 2f * (w + h) - (8f - 2f * (float) Math.PI) * cr;
        final PerimeterSink sink = PERIMETER_SINK.get();
        sink.reset();
        ClipGeometry.emitContinuousRRect(0f, 0f, w, h, cr, sink);
        return sink.total > 0f ? sink.total : (2f * (w + h) - (8f - 2f * (float) Math.PI) * cr);
    }

    private static float cubicArcLength(
            float p0x, float p0y, float p1x, float p1y, float p2x, float p2y, float p3x, float p3y) {
        final float ax = p1x - p0x, ay = p1y - p0y;
        final float bx = p2x - p1x, by = p2y - p1y;
        final float cx = p3x - p2x, cy = p3y - p2y;
        float sum = 0f;
        for (int i = 0; i < 5; i++) {
            final float t = GL5_NODES[i], mt = 1f - t;
            final float dx = 3f * mt * mt * ax + 6f * mt * t * bx + 3f * t * t * cx;
            final float dy = 3f * mt * mt * ay + 6f * mt * t * by + 3f * t * t * cy;
            sum += GL5_WEIGHTS[i] * (float) Math.hypot(dx, dy);
        }
        return sum;
    }
}
