package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.CharsetDecoder;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;

/**
 * Zero-copy validator/decoder and canonical encoder for flat UTF-8 text resources
 * ({@code nv.res.text}, {@code nativeview_store::TextRes}).
 *
 * <p>Wire layout (little-endian {@code u32} words): {@code [byte_len: u32, zero_padded_utf8_words...]}.
 */
public final class TextRes {
    public static final Key64 KIND = NvTables.Typography.FONT_FAMILY_RESOURCE_KIND;
    public static final int MAX_BYTES = NvRuntimeAbi.RES_TEXT_MAX_BYTES;

    private TextRes() {}

    /**
     * Strictly validates {@code raw} and returns a zero-copy {@link ByteBuffer} slice spanning its
     * exact UTF-8 payload bytes (without copying), or {@code null} on malformed alignment, lying
     * length, non-zero trailing pad bytes, oversized length, or invalid UTF-8.
     */
    public static ByteBuffer decodeSlice(ByteBuffer raw) {
        if (raw == null) return null;
        final int rem = raw.remaining();
        if (rem < 4 || (rem & 3) != 0) return null;
        final ByteBuffer slice = raw.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int base = slice.position();
        final int byteLen = slice.getInt(base);
        if (byteLen < 0 || byteLen > MAX_BYTES) return null;
        final int padded = (byteLen + 3) & ~3;
        if (rem != 4 + padded) return null;
        for (int i = 4 + byteLen; i < rem; i++) {
            if (slice.get(base + i) != 0) return null;
        }
        slice.position(base + 4);
        slice.limit(base + 4 + byteLen);
        if (byteLen > 0 && !isValidUtf8(slice, base + 4, base + 4 + byteLen)) {
            return null;
        }
        return slice;
    }

    /**
     * Strictly validates and decodes {@code raw} into a {@link String}, or returns {@code null}
     * when malformed.
     */
    public static String decode(ByteBuffer raw) {
        final ByteBuffer slice = decodeSlice(raw);
        if (slice == null) return null;
        final int len = slice.remaining();
        if (len == 0) return "";
        if (slice.hasArray()) {
            return new String(slice.array(), slice.arrayOffset() + slice.position(), len, StandardCharsets.UTF_8);
        }
        final CharsetDecoder utf8 = StandardCharsets.UTF_8
                .newDecoder()
                .onMalformedInput(CodingErrorAction.REPORT)
                .onUnmappableCharacter(CodingErrorAction.REPORT);
        try {
            return utf8.decode(slice).toString();
        } catch (CharacterCodingException e) {
            return null;
        }
    }

    /** Encodes {@code text} into canonical {@code nv.res.text} bytes, or {@code null} if invalid/over limit. */
    public static byte[] encode(String text) {
        if (text == null) return null;
        final int len = text.length();
        for (int i = 0; i < len; i++) {
            final char ch = text.charAt(i);
            if (Character.isHighSurrogate(ch)) {
                if (i + 1 >= len || !Character.isLowSurrogate(text.charAt(i + 1))) return null;
                i++;
            } else if (Character.isLowSurrogate(ch)) {
                return null;
            }
        }
        final byte[] utf8 = text.getBytes(StandardCharsets.UTF_8);
        if (utf8.length > MAX_BYTES) return null;
        final int padded = (utf8.length + 3) & ~3;
        final byte[] out = new byte[4 + padded];
        final int n = utf8.length;
        out[0] = (byte) (n & 0xFF);
        out[1] = (byte) ((n >>> 8) & 0xFF);
        out[2] = (byte) ((n >>> 16) & 0xFF);
        out[3] = (byte) ((n >>> 24) & 0xFF);
        System.arraycopy(utf8, 0, out, 4, n);
        return out;
    }

    private static boolean isValidUtf8(ByteBuffer b, int start, int end) {
        int i = start;
        while (i < end) {
            final int b0 = b.get(i) & 0xFF;
            if (b0 < 0x80) {
                i++;
                continue;
            }
            final int need;
            int lo = 0x80;
            int hi = 0xBF;
            if (b0 >= 0xC2 && b0 <= 0xDF) {
                need = 1;
            } else if (b0 >= 0xE0 && b0 <= 0xEF) {
                need = 2;
                if (b0 == 0xE0) lo = 0xA0;
                if (b0 == 0xED) hi = 0x9F;
            } else if (b0 >= 0xF0 && b0 <= 0xF4) {
                need = 3;
                if (b0 == 0xF0) lo = 0x90;
                if (b0 == 0xF4) hi = 0x8F;
            } else {
                return false;
            }
            if (need >= end - i) return false;
            final int b1 = b.get(i + 1) & 0xFF;
            if (b1 < lo || b1 > hi) return false;
            for (int k = 2; k <= need; k++) {
                if ((b.get(i + k) & 0xC0) != 0x80) return false;
            }
            i += need + 1;
        }
        return true;
    }
}
