package io.github.nativeview.modules.shader;

import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Utf8;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.shader.generated.NvShaderPolicy;
import io.github.nativeview.modules.shader.generated.NvShaderTables;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

/**
 * Zero-copy decoder, validator, and canonical encoder for {@code nv.res.shader_source}
 * multi-target shader bundles (matching Rust {@code ShaderSource::validate} and {@code write_words}).
 */
public final class ShaderSource {
    public static final Key64 KIND = NvShaderTables.Shader.SOURCE_RESOURCE_KIND;
    public static final int MAX_SOURCE_BYTES = NvShaderPolicy.MAX_SHADER_SOURCE_BYTES;

    public static final int LANG_SKSL = 1;
    public static final int LANG_GLSL_ES300 = 2;
    public static final int LANG_WGSL = 3;
    public static final int LANG_MSL = 4;

    private static final int BIT_SKSL = 1 << 0;
    private static final int BIT_GLSL_ES300 = 1 << 1;
    private static final int BIT_WGSL = 1 << 2;
    private static final int BIT_MSL = 1 << 3;
    private static final int ALL_LANG_MASK = BIT_SKSL | BIT_GLSL_ES300 | BIT_WGSL | BIT_MSL;

    private static final byte[] TOK_MAIN = "main".getBytes(StandardCharsets.US_ASCII);
    private static final byte[] TOK_FRAGMENT = "fragment".getBytes(StandardCharsets.US_ASCII);
    private static final byte[] TOK_STITCHABLE = "stitchable".getBytes(StandardCharsets.US_ASCII);

    /** Validation error returned by {@link #validateText(int, String)}. */
    public enum ValidationError {
        EMPTY,
        TOO_LARGE,
        DISALLOWED_CONTROL_CHAR,
        UNBALANCED_DELIMITERS,
        MISSING_ENTRY_POINT
    }

    private ShaderSource() {}

    /** Validates custom shader source text matching Rust {@code validate_shader_text}; returns {@code null} when valid. */
    public static ValidationError validateText(int lang, String src) {
        if (src == null || src.isEmpty()) {
            return ValidationError.EMPTY;
        }
        final int byteLen;
        try {
            byteLen = Utf8.encodedLength(src);
        } catch (RuntimeException e) {
            return ValidationError.DISALLOWED_CONTROL_CHAR;
        }
        if (byteLen > MAX_SOURCE_BYTES) {
            return ValidationError.TOO_LARGE;
        }
        final byte[] bytes = new byte[byteLen];
        Utf8.encode(src, bytes, 0);
        return validateUtf8Bytes(lang, bytes, 0, byteLen);
    }

    static ValidationError validateUtf8Bytes(int lang, byte[] bytes, int start, int end) {
        final int len = end - start;
        if (len <= 0) return ValidationError.EMPTY;
        if (len > MAX_SOURCE_BYTES) return ValidationError.TOO_LARGE;

        boolean allWs = true;
        int i = start;
        int parenDepth = 0;
        int braceDepth = 0;
        boolean inLineComment = false;
        int blockDepth = 0;
        boolean hasEntry = false;

        while (i < end) {
            final int b = bytes[i] & 0xFF;
            if (isDisallowedControlByte(b)) {
                return ValidationError.DISALLOWED_CONTROL_CHAR;
            }
            if (allWs && !isAsciiWs(b)) {
                allWs = false;
            }
            if (inLineComment) {
                if (b == '\n') inLineComment = false;
                i++;
                continue;
            }
            if (blockDepth > 0) {
                if (lang == LANG_WGSL && b == '/' && i + 1 < end && (bytes[i + 1] & 0xFF) == '*') {
                    blockDepth++;
                    i += 2;
                    continue;
                }
                if (b == '*' && i + 1 < end && (bytes[i + 1] & 0xFF) == '/') {
                    blockDepth--;
                    i += 2;
                    continue;
                }
                i++;
                continue;
            }
            if (b == '/' && i + 1 < end && (bytes[i + 1] & 0xFF) == '/') {
                inLineComment = true;
                i += 2;
                continue;
            }
            if (b == '/' && i + 1 < end && (bytes[i + 1] & 0xFF) == '*') {
                blockDepth = 1;
                i += 2;
                continue;
            }

            if (b == '(') {
                parenDepth++;
            } else if (b == ')') {
                if (--parenDepth < 0) return ValidationError.UNBALANCED_DELIMITERS;
            } else if (b == '{') {
                braceDepth++;
            } else if (b == '}') {
                if (--braceDepth < 0) return ValidationError.UNBALANCED_DELIMITERS;
            }

            if (!hasEntry) {
                switch (lang) {
                    case LANG_SKSL:
                    case LANG_GLSL_ES300:
                        hasEntry = b == 'm' && matchesIdentToken(bytes, start, i, end, TOK_MAIN);
                        break;
                    case LANG_WGSL:
                        hasEntry = b == '@' && matchesWgslFragmentAttr(bytes, i, end);
                        break;
                    case LANG_MSL:
                        hasEntry = (b == '[' && matchesMslStitchableAttr(bytes, i, end))
                                || (b == 'f' && matchesIdentToken(bytes, start, i, end, TOK_FRAGMENT));
                        break;
                    default:
                        return ValidationError.MISSING_ENTRY_POINT;
                }
            }
            i++;
        }

        if (allWs) return ValidationError.EMPTY;
        if (blockDepth != 0 || parenDepth != 0 || braceDepth != 0) {
            return ValidationError.UNBALANCED_DELIMITERS;
        }
        return hasEntry ? null : ValidationError.MISSING_ENTRY_POINT;
    }

    /** Zero-copy validated view over a flat {@code nv.res.shader_source} payload. */
    public static final class View {
        private final byte[] bytes;
        private final int offset;
        private final int length;

        private View(byte[] bytes, int offset, int length) {
            this.bytes = bytes;
            this.offset = offset;
            this.length = length;
        }

        public static View tryDecode(byte[] bytes) {
            if (bytes == null) return null;
            return tryDecode(bytes, 0, bytes.length);
        }

        public static View tryDecode(byte[] bytes, int offset, int length) {
            if (!validate(bytes, offset, length)) return null;
            return new View(bytes, offset, length);
        }

        public static View tryDecode(ByteBuffer src) {
            if (src == null) return null;
            final int len = src.remaining();
            final byte[] copy = new byte[len];
            src.duplicate().get(copy);
            return tryDecode(copy, 0, len);
        }

        public long contentHash() {
            return ShaderUniforms.readU64(bytes, offset);
        }

        public int languageMask() {
            return ShaderUniforms.readU32(bytes, offset + 8);
        }

        public String sksl() { return readSlot(BIT_SKSL, 0); }
        public String glslEs300() { return readSlot(BIT_GLSL_ES300, 1); }
        public String wgsl() { return readSlot(BIT_WGSL, 2); }
        public String msl() { return readSlot(BIT_MSL, 3); }

        public String forLanguage(int lang) {
            switch (lang) {
                case LANG_SKSL: return sksl();
                case LANG_GLSL_ES300: return glslEs300();
                case LANG_WGSL: return wgsl();
                case LANG_MSL: return msl();
                default: return null;
            }
        }

        private String readSlot(int bit, int slot) {
            if ((languageMask() & bit) == 0) return null;
            int off = offset + 28;
            for (int i = 0; i < slot; i++) {
                off += ShaderUniforms.readU32(bytes, offset + 12 + i * 4);
            }
            final int len = ShaderUniforms.readU32(bytes, offset + 12 + slot * 4);
            return new String(bytes, off, len, StandardCharsets.UTF_8);
        }
    }

    /** Validates {@code bytes[offset .. offset + length)} against Rust {@code ShaderSource::validate}. */
    public static boolean validate(byte[] bytes, int offset, int length) {
        if (bytes == null || offset < 0 || length < 28 || offset > bytes.length - length || (length & 3) != 0) {
            return false;
        }
        final int wordCount = length >>> 2;
        final int mask = ShaderUniforms.readU32(bytes, offset + 8);
        if (mask == 0 || (mask & ~ALL_LANG_MASK) != 0) return false;

        final int[] lens = new int[4];
        long totalBytes = 0L;
        for (int i = 0; i < 4; i++) {
            final int l = ShaderUniforms.readU32(bytes, offset + 12 + i * 4);
            if (l < 0 || l > MAX_SOURCE_BYTES) return false;
            lens[i] = l;
            totalBytes += l;
        }
        final long payloadWords = (totalBytes + 3L) >>> 2;
        if (wordCount != 7L + payloadWords) return false;

        final int payloadStart = offset + 28;
        final int padStart = payloadStart + (int) totalBytes;
        final int end = offset + length;
        for (int p = padStart; p < end; p++) {
            if (bytes[p] != 0) return false;
        }

        final int[] bits = {BIT_SKSL, BIT_GLSL_ES300, BIT_WGSL, BIT_MSL};
        final int[] langs = {LANG_SKSL, LANG_GLSL_ES300, LANG_WGSL, LANG_MSL};
        int off = payloadStart;
        for (int idx = 0; idx < 4; idx++) {
            final int l = lens[idx];
            if ((mask & bits[idx]) != 0) {
                if (!Utf8.isValid(bytes, off, l)) return false;
                if (validateUtf8Bytes(langs[idx], bytes, off, off + l) != null) return false;
            } else if (l != 0) {
                return false;
            }
            off += l;
        }
        final long storedHash = ShaderUniforms.readU64(bytes, offset);
        final long expectedHash = Xxh64.hash(bytes, offset + 8, length - 8, KIND.value());
        return storedHash == expectedHash;
    }

    /** Fluent builder encoding a validated multi-target {@code nv.res.shader_source} bundle. */
    public static final class Builder {
        private String sksl;
        private String glslEs300;
        private String wgsl;
        private String msl;

        public Builder sksl(String src) { this.sksl = src; return this; }
        public Builder glslEs300(String src) { this.glslEs300 = src; return this; }
        public Builder wgsl(String src) { this.wgsl = src; return this; }
        public Builder msl(String src) { this.msl = src; return this; }

        /** Encodes canonical wire bytes, or returns {@code null} if empty or invalid. */
        public byte[] encode() {
            int mask = 0;
            final byte[][] parts = new byte[4][];
            final String[] texts = {sksl, glslEs300, wgsl, msl};
            final int[] bits = {BIT_SKSL, BIT_GLSL_ES300, BIT_WGSL, BIT_MSL};
            final int[] langs = {LANG_SKSL, LANG_GLSL_ES300, LANG_WGSL, LANG_MSL};
            int totalBytes = 0;
            for (int i = 0; i < 4; i++) {
                if (texts[i] != null) {
                    if (validateText(langs[i], texts[i]) != null) return null;
                    final int len = Utf8.encodedLength(texts[i]);
                    final byte[] enc = new byte[len];
                    Utf8.encode(texts[i], enc, 0);
                    parts[i] = enc;
                    mask |= bits[i];
                    totalBytes += len;
                }
            }
            if (mask == 0) return null;
            final int payloadWords = (totalBytes + 3) >>> 2;
            final byte[] out = new byte[(7 + payloadWords) << 2];
            final ByteBuffer bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN);
            bb.putInt(8, mask);
            int off = 28;
            for (int i = 0; i < 4; i++) {
                final int len = parts[i] == null ? 0 : parts[i].length;
                bb.putInt(12 + i * 4, len);
                if (len > 0) {
                    System.arraycopy(parts[i], 0, out, off, len);
                    off += len;
                }
            }
            final long hash = Xxh64.hash(out, 8, out.length - 8, KIND.value());
            bb.putLong(0, hash);
            return out;
        }
    }

    private static boolean isDisallowedControlByte(int b) {
        return b == 0 || (b < 0x20 && b != '\n' && b != '\r' && b != '\t') || b == 0x7F;
    }

    private static boolean isAsciiWs(int b) {
        return b == ' ' || b == '\t' || b == '\r' || b == '\n';
    }

    private static boolean isIdByte(int b) {
        return (b >= 'A' && b <= 'Z') || (b >= 'a' && b <= 'z') || (b >= '0' && b <= '9') || b == '_';
    }

    private static boolean startsWith(byte[] bytes, int off, int end, byte[] tok) {
        if (end - off < tok.length) return false;
        for (int k = 0; k < tok.length; k++) {
            if (bytes[off + k] != tok[k]) return false;
        }
        return true;
    }

    private static boolean matchesIdentToken(byte[] bytes, int start, int i, int end, byte[] tok) {
        if (!startsWith(bytes, i, end, tok)) return false;
        final boolean beforeOk = i == start || !isIdByte(bytes[i - 1] & 0xFF);
        final int after = i + tok.length;
        final boolean afterOk = after >= end || !isIdByte(bytes[after] & 0xFF);
        return beforeOk && afterOk;
    }

    private static boolean matchesWgslFragmentAttr(byte[] bytes, int i, int end) {
        if ((bytes[i] & 0xFF) != '@') return false;
        int j = i + 1;
        while (j < end && isAsciiWs(bytes[j] & 0xFF)) j++;
        if (!startsWith(bytes, j, end, TOK_FRAGMENT)) return false;
        final int after = j + TOK_FRAGMENT.length;
        return after >= end || !isIdByte(bytes[after] & 0xFF);
    }

    private static boolean matchesMslStitchableAttr(byte[] bytes, int i, int end) {
        if (end - i < 2 || bytes[i] != '[' || bytes[i + 1] != '[') return false;
        int j = i + 2;
        while (j < end && isAsciiWs(bytes[j] & 0xFF)) j++;
        if (!startsWith(bytes, j, end, TOK_STITCHABLE)) return false;
        j += TOK_STITCHABLE.length;
        while (j < end && isAsciiWs(bytes[j] & 0xFF)) j++;
        return end - j >= 2 && bytes[j] == ']' && bytes[j + 1] == ']';
    }
}
