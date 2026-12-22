package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

/**
 * Zero-copy validator and decoder for {@code nv.res.mask_image} ({@code Visual::mask_image}),
 * {@code MaskMode} ({@code Alpha | Luminance}), and {@code BlendMode} ({@code 0..=16}),
 * shared by Android Views and Jetpack Compose.
 */
public final class MaskImage {
    public static final Key64 KIND = NvTables.Visual.MASK_IMAGE_RESOURCE_KIND;

    public final int tag;
    public final int mode;
    public final float angleDeg;
    public final float cx;
    public final float cy;
    public final float rx;
    public final float ry;
    public final float startAngleRad;
    public final int stopCount;
    private final ByteBuffer stopsBuf;
    private final int stopsByteOffset;
    public final String uri;

    private MaskImage(
            int tag, int mode, float angleDeg, float cx, float cy, float rx, float ry,
            float startAngleRad, int stopCount, ByteBuffer stopsBuf, int stopsByteOffset, String uri) {
        this.tag = tag;
        this.mode = mode;
        this.angleDeg = angleDeg;
        this.cx = cx;
        this.cy = cy;
        this.rx = rx;
        this.ry = ry;
        this.startAngleRad = startAngleRad;
        this.stopCount = stopCount;
        this.stopsBuf = stopsBuf;
        this.stopsByteOffset = stopsByteOffset;
        this.uri = uri;
    }

    public static boolean isValidBlendMode(int raw) {
        return raw >= 0 && raw <= NvRuntimeAbi.OVERRIDE_MIX_BLEND_MODE_MAX;
    }

    public boolean isLuminance() {
        return mode == NvRuntimeAbi.MASK_MODE_LUMINANCE;
    }

    /** Zero-copy stop offset read ({@code 0 <= index < stopCount}). */
    public float stopOffset(int index) {
        if (stopsBuf == null || index < 0 || index >= stopCount) return 0f;
        return Float.intBitsToFloat(stopsBuf.getInt(stopsByteOffset + index * 8));
    }

    /** Zero-copy stop packed RGBA read ({@code 0 <= index < stopCount}). */
    public int stopColor(int index) {
        if (stopsBuf == null || index < 0 || index >= stopCount) return 0;
        return stopsBuf.getInt(stopsByteOffset + index * 8 + 4);
    }

    public static MaskImage decode(byte[] bytes) {
        if (bytes == null) return null;
        return decode(ByteBuffer.wrap(bytes));
    }

    /**
     * Validates and decodes an {@code nv.res.mask_image} byte slice with zero stop-array copies
     * (zero-reserve-on-invalid). Returns {@code null} on any malformed input.
     */
    public static MaskImage decode(ByteBuffer raw) {
        if (raw == null) return null;
        final ByteBuffer buf = raw.slice().order(ByteOrder.LITTLE_ENDIAN);
        final int size = buf.remaining();
        if ((size & 3) != 0 || size < 4) return null;
        final int words = size >>> 2;

        final int hdr = buf.getInt(0);
        if ((hdr & NvRuntimeAbi.MASK_IMAGE_RESERVED_MASK) != 0) return null;
        final int mode = (hdr & NvRuntimeAbi.MASK_IMAGE_MODE_MASK) >>> NvRuntimeAbi.MASK_IMAGE_MODE_SHIFT;
        if (mode > NvRuntimeAbi.MASK_MODE_MAX) return null;
        final int tag = hdr & NvRuntimeAbi.MASK_IMAGE_TAG_MASK;

        switch (tag) {
            case NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR: {
                final int hdrW = NvRuntimeAbi.MASK_IMAGE_LINEAR_HDR_WORDS;
                if (words < hdrW) return null;
                final float angle = Float.intBitsToFloat(buf.getInt(4));
                final int count = buf.getInt(8);
                if (!Float.isFinite(angle)) return null;
                if (!validateStops(buf, words, hdrW, count)) return null;
                return new MaskImage(tag, mode, angle, 0.5f, 0.5f, 1f, 1f, 0f, count, buf, hdrW * 4, null);
            }
            case NvRuntimeAbi.MASK_IMAGE_TAG_RADIAL: {
                final int hdrW = NvRuntimeAbi.MASK_IMAGE_RADIAL_HDR_WORDS;
                if (words < hdrW) return null;
                final float cx = Float.intBitsToFloat(buf.getInt(4));
                final float cy = Float.intBitsToFloat(buf.getInt(8));
                final float rx = Float.intBitsToFloat(buf.getInt(12));
                final float ry = Float.intBitsToFloat(buf.getInt(16));
                final int count = buf.getInt(20);
                if (!Float.isFinite(cx) || !Float.isFinite(cy) || !Float.isFinite(rx) || !Float.isFinite(ry)) {
                    return null;
                }
                if (rx < 0f || ry < 0f) return null;
                if (!validateStops(buf, words, hdrW, count)) return null;
                return new MaskImage(tag, mode, 180f, cx, cy, rx, ry, 0f, count, buf, hdrW * 4, null);
            }
            case NvRuntimeAbi.MASK_IMAGE_TAG_CONIC: {
                final int hdrW = NvRuntimeAbi.MASK_IMAGE_CONIC_HDR_WORDS;
                if (words < hdrW) return null;
                final float cx = Float.intBitsToFloat(buf.getInt(4));
                final float cy = Float.intBitsToFloat(buf.getInt(8));
                final float startRad = Float.intBitsToFloat(buf.getInt(12));
                final int count = buf.getInt(16);
                if (!Float.isFinite(cx) || !Float.isFinite(cy) || !Float.isFinite(startRad)) return null;
                if (!validateStops(buf, words, hdrW, count)) return null;
                return new MaskImage(tag, mode, 180f, cx, cy, 1f, 1f, startRad, count, buf, hdrW * 4, null);
            }
            case NvRuntimeAbi.MASK_IMAGE_TAG_IMAGE: {
                final int hdrW = NvRuntimeAbi.MASK_IMAGE_IMAGE_HDR_WORDS;
                if (words < hdrW) return null;
                final int byteLen = buf.getInt(4);
                if (byteLen <= 0 || byteLen > NvRuntimeAbi.MASK_IMAGE_MAX_URI_BYTES) return null;
                final int uriWords = (byteLen + 3) >>> 2;
                if (words != hdrW + uriWords) return null;
                final int base = hdrW * 4;
                for (int pad = byteLen; pad < uriWords * 4; pad++) {
                    if (buf.get(base + pad) != 0) return null;
                }
                if (!isValidMaskUri(buf, base, byteLen)) return null;
                final byte[] tmp = new byte[byteLen];
                for (int i = 0; i < byteLen; i++) tmp[i] = buf.get(base + i);
                final String uri = new String(tmp, StandardCharsets.UTF_8);
                return new MaskImage(tag, mode, 180f, 0.5f, 0.5f, 1f, 1f, 0f, 0, null, 0, uri);
            }
            default:
                return null;
        }
    }

    private static boolean validateStops(ByteBuffer buf, int totalWords, int hdrW, int count) {
        if (count < NvRuntimeAbi.MASK_IMAGE_MIN_STOPS || count > NvRuntimeAbi.MASK_IMAGE_MAX_STOPS) return false;
        if (totalWords != hdrW + count * 2) return false;
        float prev = 0f;
        for (int i = 0; i < count; i++) {
            final float off = Float.intBitsToFloat(buf.getInt((hdrW + i * 2) * 4));
            if (!Float.isFinite(off) || off < 0f || off > 1f || off < prev) return false;
            prev = off;
        }
        return true;
    }

    private static boolean isValidUtf8(ByteBuffer buf, int off, int len) {
        int i = 0;
        while (i < len) {
            final int c0 = buf.get(off + i) & 0xFF;
            if (c0 < 0x80) {
                i += 1;
            } else if (c0 >= 0xC2 && c0 <= 0xDF) {
                if (i + 1 >= len || (buf.get(off + i + 1) & 0xC0) != 0x80) return false;
                i += 2;
            } else if (c0 >= 0xE0 && c0 <= 0xEF) {
                if (i + 2 >= len) return false;
                final int c1 = buf.get(off + i + 1) & 0xFF;
                final int c2 = buf.get(off + i + 2) & 0xFF;
                if ((c1 & 0xC0) != 0x80 || (c2 & 0xC0) != 0x80) return false;
                if (c0 == 0xE0 && c1 < 0xA0) return false;
                if (c0 == 0xED && c1 >= 0xA0) return false;
                i += 3;
            } else if (c0 >= 0xF0 && c0 <= 0xF4) {
                if (i + 3 >= len) return false;
                final int c1 = buf.get(off + i + 1) & 0xFF;
                final int c2 = buf.get(off + i + 2) & 0xFF;
                final int c3 = buf.get(off + i + 3) & 0xFF;
                if ((c1 & 0xC0) != 0x80 || (c2 & 0xC0) != 0x80 || (c3 & 0xC0) != 0x80) return false;
                if (c0 == 0xF0 && c1 < 0x90) return false;
                if (c0 == 0xF4 && c1 > 0x8F) return false;
                i += 4;
            } else {
                return false;
            }
        }
        return true;
    }

    private static boolean startsWithAsciiCI(ByteBuffer buf, int off, int len, String prefix) {
        if (len < prefix.length()) return false;
        for (int i = 0; i < prefix.length(); i++) {
            int a = buf.get(off + i) & 0xFF;
            if (a >= 'A' && a <= 'Z') a += ('a' - 'A');
            if (a != prefix.charAt(i)) return false;
        }
        return true;
    }

    private static boolean isValidMaskUri(ByteBuffer buf, int off, int len) {
        if (len <= 0 || len > NvRuntimeAbi.MASK_IMAGE_MAX_URI_BYTES) return false;
        if (!isValidUtf8(buf, off, len)) return false;
        for (int i = 0; i < len; i++) {
            final int ch = buf.get(off + i) & 0xFF;
            if (ch < 0x20 || ch == 0x7F || ch == ')' || ch == '"' || ch == '\'' || ch == '\\') return false;
            if (ch == '<' && i + 1 < len && (buf.get(off + i + 1) & 0xFF) == '/') return false;
        }
        int trim = 0;
        while (trim < len && (buf.get(off + trim) & 0xFF) == ' ') trim++;
        final int rem = len - trim;
        if (startsWithAsciiCI(buf, off + trim, rem, "javascript:")
                || startsWithAsciiCI(buf, off + trim, rem, "vbscript:")) {
            return false;
        }
        return true;
    }
}
