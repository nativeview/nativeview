package io.github.nativeview.host;

import java.nio.ByteBuffer;

/**
 * Which URI and asset strings a host may load (Rust {@code nativeview_codec::resource_uri_allowed};
 * the shared flat record vectors prove both equal).
 */
public final class ResourceUri {
    private ResourceUri() {}

    /**
     * Whether the valid UTF-8 {@code buf[offset .. offset + length)} is a URI or asset path that
     * cannot run script or escape a CSS string: not blank, no control characters, {@code )},
     * quotes, {@code \} or {@code </}, no Unicode white space in front of the scheme, and not
     * {@code javascript:}, {@code vbscript:}, {@code data:text/html} or
     * {@code data:application/xhtml}.
     */
    public static boolean allowed(ByteBuffer buf, int offset, int length) {
        final int end = offset + length;
        for (int i = offset; i < end; i++) {
            final int c = buf.get(i) & 0xFF;
            if (c < 0x20 || c == 0x7F || c == ')' || c == '"' || c == '\'' || c == '\\') return false;
            if (c == '<' && i + 1 < end && buf.get(i + 1) == '/') return false;
        }
        final int at = skipSpaces(buf, offset, end);
        if (at == end || startsWithUnicodeSpace(buf, at, end)) return false;
        if (startsWith(buf, at, end, "javascript:") || startsWith(buf, at, end, "vbscript:")) return false;
        if (!startsWith(buf, at, end, "data:")) return true;
        final int mime = skipSpaces(buf, at + 5, end);
        return !startsWith(buf, mime, end, "text/html") && !startsWith(buf, mime, end, "application/xhtml");
    }

    private static int skipSpaces(ByteBuffer buf, int at, int end) {
        int i = at;
        while (i < end && buf.get(i) == ' ') i++;
        return i;
    }

    /** ASCII case-insensitive; {@code prefix} is lower case. */
    private static boolean startsWith(ByteBuffer buf, int at, int end, String prefix) {
        if (end - at < prefix.length()) return false;
        for (int i = 0; i < prefix.length(); i++) {
            final int c = buf.get(at + i);
            if ((c >= 'A' && c <= 'Z' ? c + 32 : c) != prefix.charAt(i)) return false;
        }
        return true;
    }

    /** U+FEFF or non-ASCII white space, which other parsers strip before they look at the scheme. */
    private static boolean startsWithUnicodeSpace(ByteBuffer buf, int at, int end) {
        final int b1 = at + 1 < end ? buf.get(at + 1) & 0xFF : 0;
        final int b2 = at + 2 < end ? buf.get(at + 2) & 0xFF : 0;
        switch (buf.get(at) & 0xFF) {
            case 0xC2: return b1 == 0x85 || b1 == 0xA0;
            case 0xE1: return b1 == 0x9A && b2 == 0x80;
            case 0xE2:
                return (b1 == 0x80 && ((b2 >= 0x80 && b2 <= 0x8A) || b2 == 0xA8 || b2 == 0xA9 || b2 == 0xAF))
                        || (b1 == 0x81 && b2 == 0x9F);
            case 0xE3: return b1 == 0x80 && b2 == 0x80;
            case 0xEF: return b1 == 0xBB && b2 == 0xBF;
            default: return false;
        }
    }
}
