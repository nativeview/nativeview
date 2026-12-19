package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;

import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;

/**
 * Zero-allocation Java helpers mirroring {@code nv/host/leaf_measure.hpp} for
 * {@link NativeRuntime.LeafMeasurer} callbacks invoked during runtime Taffy layout.
 */
public final class LeafMeasure {
    private LeafMeasure() {}

    /** Reusable owner-thread scratch view of {@code NvLeafMeasureInput} fields. */
    public static final class Input {
        public int nodeId;
        public int flags;
        public float knownWidth;
        public float knownHeight;
        public float availWidth;
        public float availHeight;
        public int availWidthKind;
        public int availHeightKind;
        public float paddingX;
        public float paddingY;
        public float borderWidth;
        public float aspectRatio;
        public float fontSize;
        public int fontWeight;
        public int[] rowWords;
        public ByteBuffer textSlab;

        public void set(
                int nodeId,
                int flags,
                float knownWidth,
                float knownHeight,
                float availWidth,
                float availHeight,
                int availWidthKind,
                int availHeightKind,
                float paddingX,
                float paddingY,
                float borderWidth,
                float aspectRatio,
                float fontSize,
                int fontWeight,
                int[] rowWords,
                ByteBuffer textSlab) {
            this.nodeId = nodeId;
            this.flags = flags;
            this.knownWidth = knownWidth;
            this.knownHeight = knownHeight;
            this.availWidth = availWidth;
            this.availHeight = availHeight;
            this.availWidthKind = availWidthKind;
            this.availHeightKind = availHeightKind;
            this.paddingX = paddingX;
            this.paddingY = paddingY;
            this.borderWidth = borderWidth;
            this.aspectRatio = aspectRatio;
            this.fontSize = fontSize;
            this.fontWeight = fontWeight;
            this.rowWords = rowWords;
            this.textSlab = textSlab;
        }
    }

    public static float clampNonNeg(float v) {
        return Float.isFinite(v) && v >= 0f ? v : 0f;
    }

    public static boolean hasKnown(float v) {
        return Float.isFinite(v);
    }

    public static boolean hasVisualChildren(int flags) {
        return (flags & NvRuntimeAbi.LEAF_MEASURE_HAS_VISUAL_CHILDREN) != 0;
    }

    /** Reads an unsigned packed bitfield ({@code bool}, {@code enum}, {@code u32}) from {@code rowWords}. */
    public static int rowBits(int[] rowWords, FieldSpec spec, int fallback) {
        if (rowWords == null || spec == null || spec.word >= rowWords.length) return fallback;
        final int w = rowWords[spec.word];
        if (spec.bits == 32) return w;
        final int mask = (1 << spec.bits) - 1;
        return (w >>> spec.shift) & mask;
    }

    private static final ThreadLocal<byte[]> STR_SCRATCH = ThreadLocal.withInitial(() -> new byte[128]);
    private static final ThreadLocal<float[]> LINE_SIZE_SCRATCH = ThreadLocal.withInitial(() -> new float[2]);

    /** Reads a two-word {@code Str} ({@code offset, len}) slice from {@code textSlab}, or {@code ""}. */
    public static String rowStr(int[] rowWords, ByteBuffer textSlab, FieldSpec spec) {
        if (rowWords == null || textSlab == null || spec == null || spec.word + 1 >= rowWords.length) {
            return "";
        }
        final int off = rowWords[spec.word];
        final int len = rowWords[spec.word + 1];
        final int limit = textSlab.capacity();
        if (len <= 0 || off < 0 || off > limit || len > limit - off) return "";
        if (textSlab.hasArray()) {
            return new String(textSlab.array(), textSlab.arrayOffset() + off, len, StandardCharsets.UTF_8);
        }
        byte[] bytes = STR_SCRATCH.get();
        if (bytes.length < len) {
            bytes = new byte[Math.max(len, bytes.length * 2)];
            STR_SCRATCH.set(bytes);
        }
        final int prevPos = ((Buffer) textSlab).position();
        final int prevLim = ((Buffer) textSlab).limit();
        ((Buffer) textSlab).limit(off + len);
        ((Buffer) textSlab).position(off);
        try {
            textSlab.get(bytes, 0, len);
        } finally {
            ((Buffer) textSlab).limit(prevLim);
            ((Buffer) textSlab).position(prevPos);
        }
        return new String(bytes, 0, len, StandardCharsets.UTF_8);
    }

    /**
     * Measures each line of {@code lines} (labels joined one per line, e.g. a {@code sizing_labels}
     * row field) unwrapped with {@code measurer} ({@code null}: zero widths, lines still counted) and
     * writes {@code [maxWidth, sumWidth, maxHeight, count]} (widths and height rounded up) to
     * {@code out}. Mirrors C++ {@code nv::host::leaf_measure_lines}.
     */
    public static void measureLines(
            NativeRuntime.TextMeasurer measurer, String lines, float fontSize, int fontWeight, float[] out) {
        out[0] = 0f;
        out[1] = 0f;
        out[2] = 0f;
        out[3] = 0f;
        if (lines == null || lines.isEmpty()) return;
        final float[] size = LINE_SIZE_SCRATCH.get();
        int start = 0;
        while (true) {
            final int end = lines.indexOf('\n', start);
            final String line = end < 0 ? lines.substring(start) : lines.substring(start, end);
            out[3] += 1f;
            if (!line.isEmpty() && measurer != null) {
                size[0] = 0f;
                size[1] = 0f;
                measurer.measure(line, fontSize, fontWeight, Float.POSITIVE_INFINITY, size);
                final float w = (float) Math.ceil(clampNonNeg(size[0]));
                out[0] = Math.max(out[0], w);
                out[1] += w;
                out[2] = Math.max(out[2], (float) Math.ceil(clampNonNeg(size[1])));
            }
            if (end < 0) return;
            start = end + 1;
        }
    }

    /**
     * Resolves content-box size for a fixed-size leaf control (e.g. switch capsule or checkbox),
     * subtracting explicit {@code Layout} padding and {@code Visual} border and honoring
     * {@code knownWidth}/{@code knownHeight}.
     */
    public static boolean fixedBox(Input in, float boxW, float boxH, float[] outWh) {
        if (hasVisualChildren(in.flags)) return false;
        final float insetX = clampNonNeg(in.paddingX) + clampNonNeg(in.borderWidth) * 2f;
        final float insetY = clampNonNeg(in.paddingY) + clampNonNeg(in.borderWidth) * 2f;
        final float contentW = Math.max(0f, boxW - insetX);
        final float contentH = Math.max(0f, boxH - insetY);
        outWh[0] = hasKnown(in.knownWidth) ? clampNonNeg(in.knownWidth) : contentW;
        outWh[1] = hasKnown(in.knownHeight) ? clampNonNeg(in.knownHeight) : contentH;
        return true;
    }

    /**
     * Resolves content-box size for a horizontally clampable leaf control (e.g. progress, select,
     * date picker) whose width clamps to definite {@code availWidth} and uses {@code minW} under
     * {@code AVAIL_SPACE_MIN_CONTENT}.
     */
    public static boolean clampedBox(
            Input in, float defaultW, float defaultH, float minW, float[] outWh) {
        if (hasVisualChildren(in.flags)) return false;
        final float insetX = clampNonNeg(in.paddingX) + clampNonNeg(in.borderWidth) * 2f;
        final float insetY = clampNonNeg(in.paddingY) + clampNonNeg(in.borderWidth) * 2f;
        final float contentW = Math.max(0f, defaultW - insetX);
        final float contentH = Math.max(0f, defaultH - insetY);
        final float minFloorW = Math.max(0f, minW - insetX);
        float intrinsicW = contentW;
        if (in.availWidthKind == NvRuntimeAbi.AVAIL_SPACE_DEFINITE) {
            intrinsicW = Math.min(contentW, clampNonNeg(in.availWidth));
        } else if (in.availWidthKind == NvRuntimeAbi.AVAIL_SPACE_MIN_CONTENT) {
            intrinsicW = minFloorW;
        }
        outWh[0] = hasKnown(in.knownWidth) ? clampNonNeg(in.knownWidth) : intrinsicW;
        outWh[1] = hasKnown(in.knownHeight) ? clampNonNeg(in.knownHeight) : contentH;
        return true;
    }
}
