package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Objects;

/**
 * Zero-copy validator/decoder and resolver for {@code nv.res.box_borders}
 * ({@code Visual::box_borders}), shared by Android Views and Jetpack Compose.
 */
public final class BoxBorders {
    public static final Key64 KIND = NvTables.Visual.BOX_BORDERS_RESOURCE_KIND;

    /** Default Tailwind v4 focus ring color ({@code rgba(59, 130, 246, 128)}). */
    public static final int DEFAULT_RING_COLOR_RGBA = 0x80F6823B;

    /** Minimum border/outline width ({@code 1.5px}) required to render twin lines for {@code DOUBLE}. */
    public static final float DOUBLE_BORDER_MIN_WIDTH = NvRuntimeAbi.BORDER_DOUBLE_MIN_WIDTH_TENTHS * 0.1f;

    private static final int NEG_ZERO_BITS = 0x80000000;
    private static final float[] GL5_NODES = {
            0.04691008f, 0.23076534f, 0.5f, 0.76923466f, 0.95308992f
    };
    private static final float[] GL5_WEIGHTS = {
            0.11846344f, 0.23931434f, 0.28444444f, 0.23931434f, 0.11846344f
    };

    /** Custom visual dash geometry carried optionally in the trailing 3 words of {@code nv.res.box_borders}. */
    public static final class DashPattern {
        public final float on;
        public final float off;
        public final int cap;
        public final int align;

        public DashPattern(float on, float off, int cap, int align) {
            this.on = on;
            this.off = off;
            this.cap = cap;
            this.align = align;
        }

        @Override
        public boolean equals(Object obj) {
            if (this == obj) return true;
            if (!(obj instanceof DashPattern)) return false;
            final DashPattern o = (DashPattern) obj;
            return Float.floatToIntBits(on) == Float.floatToIntBits(o.on)
                    && Float.floatToIntBits(off) == Float.floatToIntBits(o.off)
                    && cap == o.cap
                    && align == o.align;
        }

        @Override
        public int hashCode() {
            int h = Float.floatToIntBits(on);
            h = 31 * h + Float.floatToIntBits(off);
            h = 31 * h + cap;
            h = 31 * h + align;
            return h;
        }
    }

    /** Path-level dash intervals and endcap resolved for a stroke thickness and contour perimeter. */
    public static final class ResolvedDash {
        public final float on;
        public final float off;
        public final int cap;

        public ResolvedDash(float on, float off, int cap) {
            this.on = on;
            this.off = off;
            this.cap = cap;
        }

        @Override
        public boolean equals(Object obj) {
            if (this == obj) return true;
            if (!(obj instanceof ResolvedDash)) return false;
            final ResolvedDash o = (ResolvedDash) obj;
            return Float.floatToIntBits(on) == Float.floatToIntBits(o.on)
                    && Float.floatToIntBits(off) == Float.floatToIntBits(o.off)
                    && cap == o.cap;
        }

        @Override
        public int hashCode() {
            int h = Float.floatToIntBits(on);
            h = 31 * h + Float.floatToIntBits(off);
            h = 31 * h + cap;
            return h;
        }
    }

    public final int sideWidthMask;
    public final int sideColorMask;
    public final int sideStyleMask;
    public final boolean logicalInline;
    public final float widthTop, widthRight, widthBottom, widthLeft;
    public final int colorTop, colorRight, colorBottom, colorLeft;
    public final int styleTop, styleRight, styleBottom, styleLeft;
    public final int ringFlags;
    public final float ringWidth;
    public final int ringColor;
    public final float ringOffsetWidth;
    public final int ringOffsetColor;
    public final boolean ringInset;
    /** Optional custom dash pattern ({@code null} when absent). */
    public final DashPattern dash;

    private BoxBorders(
            int sideWidthMask, int sideColorMask, int sideStyleMask, boolean logicalInline,
            float widthTop, float widthRight, float widthBottom, float widthLeft,
            int colorTop, int colorRight, int colorBottom, int colorLeft,
            int styleTop, int styleRight, int styleBottom, int styleLeft,
            int ringFlags, float ringWidth, int ringColor,
            float ringOffsetWidth, int ringOffsetColor, boolean ringInset, DashPattern dash) {
        this.sideWidthMask = sideWidthMask;
        this.sideColorMask = sideColorMask;
        this.sideStyleMask = sideStyleMask;
        this.logicalInline = logicalInline;
        this.widthTop = widthTop;
        this.widthRight = widthRight;
        this.widthBottom = widthBottom;
        this.widthLeft = widthLeft;
        this.colorTop = colorTop;
        this.colorRight = colorRight;
        this.colorBottom = colorBottom;
        this.colorLeft = colorLeft;
        this.styleTop = styleTop;
        this.styleRight = styleRight;
        this.styleBottom = styleBottom;
        this.styleLeft = styleLeft;
        this.ringFlags = ringFlags;
        this.ringWidth = ringWidth;
        this.ringColor = ringColor;
        this.ringOffsetWidth = ringOffsetWidth;
        this.ringOffsetColor = ringOffsetColor;
        this.ringInset = ringInset;
        this.dash = dash;
    }

    public boolean hasSides() {
        return (sideWidthMask | sideColorMask | sideStyleMask) != 0;
    }

    public boolean hasRing() {
        return (ringFlags & NvRuntimeAbi.BOX_BORDERS_RING_ANY_MASK) != 0;
    }

    public boolean hasDash() {
        return dash != null;
    }

    private float widthAt(int slot) {
        switch (slot) {
            case 0: return widthTop;
            case 1: return widthRight;
            case 2: return widthBottom;
            default: return widthLeft;
        }
    }

    private int colorAt(int slot) {
        switch (slot) {
            case 0: return colorTop;
            case 1: return colorRight;
            case 2: return colorBottom;
            default: return colorLeft;
        }
    }

    private int styleAt(int slot) {
        switch (slot) {
            case 0: return styleTop;
            case 1: return styleRight;
            case 2: return styleBottom;
            default: return styleLeft;
        }
    }

    /** Caller-owned reusable resolved target for 0-allocation draw loops. */
    public static final class Resolved {
        public final float[] widths = new float[4];
        public final int[] colors = new int[4];
        public final int[] styles = new int[4];
        public float ringWidth;
        public int ringColor;
        public float ringOffsetWidth;
        public int ringOffsetColor;
        public boolean ringInset;
        public DashPattern dash;

        public boolean isUniformBorder() {
            return widths[1] == widths[0] && widths[2] == widths[0] && widths[3] == widths[0]
                    && colors[1] == colors[0] && colors[2] == colors[0] && colors[3] == colors[0]
                    && styles[1] == styles[0] && styles[2] == styles[0] && styles[3] == styles[0];
        }

        /** Effective uniform border width (dp), treating {@code NONE} as {@code 0}; minimum side width when non-uniform. */
        public float uniformWidth() {
            float m = Float.POSITIVE_INFINITY;
            for (int i = 0; i < 4; i++) {
                final float w = styles[i] == NvTables.Values.BorderStyle.NONE ? 0f : cleanNonNeg(widths[i]);
                if (w < m) m = w;
            }
            return m;
        }

        public boolean hasVisibleBorder() {
            for (int i = 0; i < 4; i++) {
                if (widths[i] > 0f && styles[i] != NvTables.Values.BorderStyle.NONE && ((colors[i] >>> 24) & 0xFF) > 0) {
                    return true;
                }
            }
            return false;
        }

        public boolean hasVisibleRing() {
            return ringWidth > 0f && ((ringColor >>> 24) & 0xFF) > 0;
        }

        public float ringOutsetExtent() {
            if (ringInset || !Float.isFinite(ringWidth) || ringWidth <= 0f) return 0f;
            final float off = (Float.isFinite(ringOffsetWidth) && ringOffsetWidth > 0f) ? ringOffsetWidth : 0f;
            final float total = off + ringWidth;
            return (Float.isFinite(total) && total > 0f) ? total : 0f;
        }
    }

    /** Validates and decodes an {@code nv.res.box_borders} payload; {@code null} when malformed. */
    public static BoxBorders decode(ByteBuffer src) {
        if (src == null) return null;
        final ByteBuffer b = src.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int bytes = b.remaining();
        if ((bytes & 3) != 0 || bytes < NvRuntimeAbi.BOX_BORDERS_HEADER_WORDS * 4) return null;
        final int base = b.position();
        final int words = bytes / 4;
        final int flags = b.getInt(base);
        final boolean hasSides = (flags & NvRuntimeAbi.BOX_BORDERS_ANY_SIDE_MASK) != 0;
        final boolean hasRing = (flags & NvRuntimeAbi.BOX_BORDERS_RING_ANY_MASK) != 0;
        final boolean hasSem = (flags & NvRuntimeAbi.BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS) != 0;
        if ((flags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_INSET) != 0
                && (flags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_INSET_SET) == 0) {
            return null;
        }
        if ((flags & NvRuntimeAbi.BOX_BORDERS_FLAG_LOGICAL_INLINE) != 0 && !hasSides) return null;

        final int ss = (flags >>> NvRuntimeAbi.BOX_BORDERS_SIDE_STYLE_SHIFT) & 0x0F;
        int st0 = NvTables.Values.BorderStyle.SOLID;
        int st1 = NvTables.Values.BorderStyle.SOLID;
        int st2 = NvTables.Values.BorderStyle.SOLID;
        int st3 = NvTables.Values.BorderStyle.SOLID;
        for (int i = 0; i < 4; i++) {
            final int shift = NvRuntimeAbi.BOX_BORDERS_STYLE_BITS_SHIFT + i * NvRuntimeAbi.BOX_BORDERS_STYLE_BITS_PER_SIDE;
            final int st = (flags >>> shift) & NvRuntimeAbi.BOX_BORDERS_STYLE_MASK;
            if ((ss & (1 << i)) != 0) {
                if (st > NvRuntimeAbi.BOX_BORDERS_BORDER_STYLE_MAX) return null;
                if (i == 0) st0 = st;
                else if (i == 1) st1 = st;
                else if (i == 2) st2 = st;
                else st3 = st;
            } else if (st != 0) {
                return null;
            }
        }

        final int baseWords = NvRuntimeAbi.BOX_BORDERS_HEADER_WORDS
                + (hasSides ? NvRuntimeAbi.BOX_BORDERS_SIDES_WORDS : 0)
                + (hasRing ? NvRuntimeAbi.BOX_BORDERS_RING_WORDS : 0)
                + (hasSem ? NvRuntimeAbi.BOX_BORDERS_SEMANTIC_WORDS : 0);
        final boolean hasDash = words == baseWords + NvRuntimeAbi.BOX_BORDERS_DASH_WORDS;
        if ((words != baseWords && !hasDash) || words > NvRuntimeAbi.BOX_BORDERS_MAX_WORDS) return null;
        if (!hasSides && !hasRing && !hasDash) return null;

        final int sw = (flags >>> NvRuntimeAbi.BOX_BORDERS_SIDE_WIDTH_SHIFT) & 0x0F;
        final int sc = (flags >>> NvRuntimeAbi.BOX_BORDERS_SIDE_COLOR_SHIFT) & 0x0F;
        int cursor = NvRuntimeAbi.BOX_BORDERS_HEADER_WORDS;

        float w0 = 0f, w1 = 0f, w2 = 0f, w3 = 0f;
        int c0 = 0, c1 = 0, c2 = 0, c3 = 0;
        if (hasSides) {
            for (int i = 0; i < 4; i++) {
                final int rawW = b.getInt(base + (cursor + i) * 4);
                if ((sw & (1 << i)) != 0) {
                    if (rawW == NEG_ZERO_BITS) return null;
                    final float w = Float.intBitsToFloat(rawW);
                    if (!Float.isFinite(w) || w < 0f) return null;
                    if (i == 0) w0 = w;
                    else if (i == 1) w1 = w;
                    else if (i == 2) w2 = w;
                    else w3 = w;
                } else if (rawW != 0) {
                    return null;
                }
                final int rawC = b.getInt(base + (cursor + 4 + i) * 4);
                if ((sc & (1 << i)) != 0) {
                    if (i == 0) c0 = rawC;
                    else if (i == 1) c1 = rawC;
                    else if (i == 2) c2 = rawC;
                    else c3 = rawC;
                } else if (rawC != 0) {
                    return null;
                }
            }
            cursor += NvRuntimeAbi.BOX_BORDERS_SIDES_WORDS;
        }

        float ringW = 0f, ringOffW = 0f;
        int ringC = 0, ringOffC = 0;
        if (hasRing) {
            final int rawRw = b.getInt(base + cursor * 4);
            if ((flags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH) != 0) {
                if (rawRw == NEG_ZERO_BITS) return null;
                ringW = Float.intBitsToFloat(rawRw);
                if (!Float.isFinite(ringW) || ringW < 0f) return null;
            } else if (rawRw != 0) {
                return null;
            }
            final int rawRc = b.getInt(base + (cursor + 1) * 4);
            if ((flags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_COLOR) != 0) {
                ringC = rawRc;
            } else if (rawRc != 0) {
                return null;
            }
            final int rawOw = b.getInt(base + (cursor + 2) * 4);
            if ((flags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_OFFSET_WIDTH) != 0) {
                if (rawOw == NEG_ZERO_BITS) return null;
                ringOffW = Float.intBitsToFloat(rawOw);
                if (!Float.isFinite(ringOffW) || ringOffW < 0f) return null;
            } else if (rawOw != 0) {
                return null;
            }
            final int rawOc = b.getInt(base + (cursor + 3) * 4);
            if ((flags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_OFFSET_COLOR) != 0) {
                ringOffC = rawOc;
            } else if (rawOc != 0) {
                return null;
            }
            cursor += NvRuntimeAbi.BOX_BORDERS_RING_WORDS;
        }

        if (hasSem) {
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
                if (!present[i]) return null;
                if ((raw & NvRuntimeAbi.SEMANTIC_SLOT_ROLE_MASK) >= NvRuntimeAbi.SEMANTIC_COLOR_COUNT) return null;
                if ((raw & NvRuntimeAbi.SEMANTIC_SLOT_ALPHA_FLAG) == 0 && (raw >>> 8) != 0) return null;
                anyBound = true;
            }
            if (!anyBound) return null;
            cursor += NvRuntimeAbi.BOX_BORDERS_SEMANTIC_WORDS;
        }

        DashPattern dash = null;
        if (hasDash) {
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
            dash = new DashPattern(on, off, cap, align);
        }

        return new BoxBorders(
                sw, sc, ss, (flags & NvRuntimeAbi.BOX_BORDERS_FLAG_LOGICAL_INLINE) != 0,
                w0, w1, w2, w3, c0, c1, c2, c3, st0, st1, st2, st3,
                flags & NvRuntimeAbi.BOX_BORDERS_RING_ANY_MASK,
                ringW, ringC, ringOffW, ringOffC,
                (flags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_INSET) != 0, dash);
    }

    private static float cleanNonNeg(float v) {
        return (Float.isFinite(v) && v > 0f) ? v : 0f;
    }

    /** Resolves physical per-side borders and optional focus ring into {@code out} (0 allocations). */
    public static void resolve(
            float baseWidth, int baseColor, int baseStyle,
            BoxBorders borders, boolean isRtl, Resolved out) {
        final int effBaseStyle = (baseStyle >= 0 && baseStyle <= NvRuntimeAbi.BOX_BORDERS_BORDER_STYLE_MAX)
                ? baseStyle : NvTables.Values.BorderStyle.SOLID;
        final float rawBase = cleanNonNeg(baseWidth);
        final float effBaseW = effBaseStyle == NvTables.Values.BorderStyle.NONE ? 0f : rawBase;
        for (int i = 0; i < 4; i++) {
            out.widths[i] = effBaseW;
            out.colors[i] = baseColor;
            out.styles[i] = effBaseStyle;
        }
        out.ringWidth = 0f;
        out.ringColor = 0;
        out.ringOffsetWidth = 0f;
        out.ringOffsetColor = 0;
        out.ringInset = false;
        out.dash = null;
        if (borders == null) return;
        out.dash = borders.dash;

        if (borders.hasSides()) {
            for (int phys = 0; phys < 4; phys++) {
                final int slot = (borders.logicalInline && isRtl)
                        ? (phys == 1 ? 3 : (phys == 3 ? 1 : phys))
                        : phys;
                final int bit = 1 << slot;
                final int st = (borders.sideStyleMask & bit) != 0 ? borders.styleAt(slot) : effBaseStyle;
                final float w = st == NvTables.Values.BorderStyle.NONE
                        ? 0f
                        : ((borders.sideWidthMask & bit) != 0 ? cleanNonNeg(borders.widthAt(slot)) : rawBase);
                final int c = (borders.sideColorMask & bit) != 0 ? borders.colorAt(slot) : baseColor;
                out.widths[phys] = w;
                out.colors[phys] = c;
                out.styles[phys] = st;
            }
        }

        if ((borders.ringFlags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH) != 0
                && Float.isFinite(borders.ringWidth) && borders.ringWidth > 0f) {
            out.ringWidth = borders.ringWidth;
            out.ringColor = (borders.ringFlags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_COLOR) != 0
                    ? borders.ringColor : DEFAULT_RING_COLOR_RGBA;
            out.ringOffsetWidth = (borders.ringFlags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_OFFSET_WIDTH) != 0
                    ? cleanNonNeg(borders.ringOffsetWidth) : 0f;
            out.ringOffsetColor = (borders.ringFlags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_OFFSET_COLOR) != 0
                    ? borders.ringOffsetColor : 0;
            out.ringInset = (borders.ringFlags & NvRuntimeAbi.BOX_BORDERS_FLAG_RING_INSET_SET) != 0
                    && borders.ringInset;
        }
    }

    /**
     * Returns {@code [onPx, offPx]} dash intervals for {@code DASHED}/{@code DOTTED}, else {@code null}.
     * {@code DOTTED} uses {@code [0.01, 2*w]} with round caps so dots keep a full {@code w} gap.
     */
    public static float[] dashPattern(int borderStyle, float strokeWidth) {
        final float w = Math.max(1f, strokeWidth);
        if (borderStyle == NvTables.Values.BorderStyle.DASHED) return new float[]{3f * w, 2f * w};
        if (borderStyle == NvTables.Values.BorderStyle.DOTTED) return new float[]{0.01f, 2f * w};
        return null;
    }

    /**
     * Resolves a border style and optional custom {@link DashPattern} into path-level intervals
     * with even closed-perimeter scaling and round/square endcap compensation preserving
     * {@code pathOn + pathOff == vOn + vOff}. Matches Rust {@code nativeview_engine::resolve_dash_pattern}.
     */
    public static ResolvedDash resolveDashPattern(
            int borderStyle, float strokeWidth, float perimeterPx, DashPattern pattern) {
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
        return new ResolvedDash(on, off, cap);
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

    /**
     * Exact perimeter of a rounded rectangle {@code (w × h)} with uniform radius {@code r} and
     * circular or G2 continuous corners (single-sourced via {@link ClipGeometry#emitContinuousRRect}).
     */
    public static float rrectPerimeter(float w, float h, float r, boolean continuous) {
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

    @Override
    public boolean equals(Object obj) {
        if (this == obj) return true;
        if (!(obj instanceof BoxBorders)) return false;
        final BoxBorders o = (BoxBorders) obj;
        return sideWidthMask == o.sideWidthMask
                && sideColorMask == o.sideColorMask
                && sideStyleMask == o.sideStyleMask
                && logicalInline == o.logicalInline
                && Float.floatToIntBits(widthTop) == Float.floatToIntBits(o.widthTop)
                && Float.floatToIntBits(widthRight) == Float.floatToIntBits(o.widthRight)
                && Float.floatToIntBits(widthBottom) == Float.floatToIntBits(o.widthBottom)
                && Float.floatToIntBits(widthLeft) == Float.floatToIntBits(o.widthLeft)
                && colorTop == o.colorTop && colorRight == o.colorRight
                && colorBottom == o.colorBottom && colorLeft == o.colorLeft
                && styleTop == o.styleTop && styleRight == o.styleRight
                && styleBottom == o.styleBottom && styleLeft == o.styleLeft
                && ringFlags == o.ringFlags
                && Float.floatToIntBits(ringWidth) == Float.floatToIntBits(o.ringWidth)
                && ringColor == o.ringColor
                && Float.floatToIntBits(ringOffsetWidth) == Float.floatToIntBits(o.ringOffsetWidth)
                && ringOffsetColor == o.ringOffsetColor
                && ringInset == o.ringInset
                && Objects.equals(dash, o.dash);
    }

    @Override
    public int hashCode() {
        int h = sideWidthMask;
        h = 31 * h + sideColorMask;
        h = 31 * h + sideStyleMask;
        h = 31 * h + (logicalInline ? 1 : 0);
        h = 31 * h + Float.floatToIntBits(widthTop);
        h = 31 * h + Float.floatToIntBits(widthRight);
        h = 31 * h + Float.floatToIntBits(widthBottom);
        h = 31 * h + Float.floatToIntBits(widthLeft);
        h = 31 * h + colorTop;
        h = 31 * h + colorRight;
        h = 31 * h + colorBottom;
        h = 31 * h + colorLeft;
        h = 31 * h + styleTop;
        h = 31 * h + styleRight;
        h = 31 * h + styleBottom;
        h = 31 * h + styleLeft;
        h = 31 * h + ringFlags;
        h = 31 * h + Float.floatToIntBits(ringWidth);
        h = 31 * h + ringColor;
        h = 31 * h + Float.floatToIntBits(ringOffsetWidth);
        h = 31 * h + ringOffsetColor;
        h = 31 * h + (ringInset ? 1 : 0);
        h = 31 * h + Objects.hashCode(dash);
        return h;
    }
}
