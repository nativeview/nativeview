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
    public static final int MAX_SPIRV_BYTES = NvShaderPolicy.MAX_SHADER_SPIRV_BYTES;
    /** Fixed header words (hash lo/hi, language mask, SPIR-V word count) before the SPIR-V words. */
    private static final int HEADER_WORDS = NvShaderPolicy.SHADER_SOURCE_HEADER_WORDS;
    /** Text shading-language slots (SkSL, GLSL ES 3.00, WGSL, MSL, HLSL) in the string pack. */
    private static final int TEXT_TARGETS = NvShaderPolicy.SHADER_SOURCE_TEXT_TARGETS;
    public static final int MAX_SPIRV_WORDS = MAX_SPIRV_BYTES >>> 2;
    public static final int SPIRV_MAGIC = NvShaderPolicy.SHADER_SPIRV_MAGIC;
    public static final int SPIRV_MIN_WORDS = NvShaderPolicy.SHADER_SPIRV_MIN_WORDS;

    public static final int LANG_SKSL = 1;
    public static final int LANG_GLSL_ES300 = 2;
    public static final int LANG_WGSL = 3;
    public static final int LANG_MSL = 4;
    public static final int LANG_HLSL = 5;
    public static final int LANG_SPIRV = 6;

    private static final int BIT_SKSL = 1 << 0;
    private static final int BIT_GLSL_ES300 = 1 << 1;
    private static final int BIT_WGSL = 1 << 2;
    private static final int BIT_MSL = 1 << 3;
    private static final int BIT_HLSL = 1 << 4;
    private static final int BIT_SPIRV = 1 << 5;
    private static final int ALL_LANG_MASK =
            BIT_SKSL | BIT_GLSL_ES300 | BIT_WGSL | BIT_MSL | BIT_HLSL | BIT_SPIRV;

    private static final byte[] TOK_MAIN = "main".getBytes(StandardCharsets.US_ASCII);
    private static final byte[] TOK_FS_MAIN = "fs_main".getBytes(StandardCharsets.US_ASCII);
    private static final byte[] TOK_FRAGMENT = "fragment".getBytes(StandardCharsets.US_ASCII);
    private static final byte[] TOK_STITCHABLE = "stitchable".getBytes(StandardCharsets.US_ASCII);
    private static final int[] SLOT_BITS = {BIT_SKSL, BIT_GLSL_ES300, BIT_WGSL, BIT_MSL, BIT_HLSL};
    private static final int[] SLOT_LANGS = {LANG_SKSL, LANG_GLSL_ES300, LANG_WGSL, LANG_MSL, LANG_HLSL};

    /** Validation error returned by {@link #validateText(int, String)} and SPIR-V validators. */
    public enum ValidationError {
        EMPTY,
        TOO_LARGE,
        DISALLOWED_CONTROL_CHAR,
        UNBALANCED_DELIMITERS,
        MISSING_ENTRY_POINT,
        INVALID_SPIRV,
        BINARY_TARGET_NOT_TEXT
    }

    private ShaderSource() {}

    /** Validates an aligned SPIR-V word stream matching Rust {@code validate_spirv_words}; returns {@code null} when valid. */
    public static ValidationError validateSpirvWords(int[] words) {
        if (words == null || words.length == 0) {
            return ValidationError.EMPTY;
        }
        if (words.length > MAX_SPIRV_WORDS) {
            return ValidationError.TOO_LARGE;
        }
        if (words.length < SPIRV_MIN_WORDS) {
            return ValidationError.INVALID_SPIRV;
        }
        if (words[0] != SPIRV_MAGIC || words[3] == 0 || words[4] != 0) {
            return ValidationError.INVALID_SPIRV;
        }
        return null;
    }

    /** Validates a 4-byte-aligned little-endian SPIR-V byte slice matching Rust {@code validate_spirv_bytes}; returns {@code null} when valid. */
    public static ValidationError validateSpirvBytes(byte[] bytes, int offset, int length) {
        if (bytes == null) {
            return ValidationError.EMPTY;
        }
        if (offset < 0 || length < 0 || offset > bytes.length - length) {
            return ValidationError.INVALID_SPIRV;
        }
        if (length == 0) {
            return ValidationError.EMPTY;
        }
        if ((length & 3) != 0) {
            return ValidationError.INVALID_SPIRV;
        }
        if (length > MAX_SPIRV_BYTES) {
            return ValidationError.TOO_LARGE;
        }
        if (length < SPIRV_MIN_WORDS * 4) {
            return ValidationError.INVALID_SPIRV;
        }
        final int magic = ShaderUniforms.readU32(bytes, offset);
        final int bound = ShaderUniforms.readU32(bytes, offset + 12);
        final int schema = ShaderUniforms.readU32(bytes, offset + 16);
        if (magic != SPIRV_MAGIC || bound == 0 || schema != 0) {
            return ValidationError.INVALID_SPIRV;
        }
        return null;
    }

    /** Validates custom shader source text matching Rust {@code validate_shader_text}; returns {@code null} when valid. */
    public static ValidationError validateText(int lang, String src) {
        if (lang == LANG_SPIRV) {
            return ValidationError.BINARY_TARGET_NOT_TEXT;
        }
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
        if (lang == LANG_SPIRV) {
            return ValidationError.BINARY_TARGET_NOT_TEXT;
        }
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
                    case LANG_HLSL:
                        hasEntry = (b == 'm' && matchesIdentToken(bytes, start, i, end, TOK_MAIN))
                                || (b == 'f' && matchesIdentToken(bytes, start, i, end, TOK_FS_MAIN));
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

    private static int langBit(int lang) {
        switch (lang) {
            case LANG_SKSL: return BIT_SKSL;
            case LANG_GLSL_ES300: return BIT_GLSL_ES300;
            case LANG_WGSL: return BIT_WGSL;
            case LANG_MSL: return BIT_MSL;
            case LANG_HLSL: return BIT_HLSL;
            case LANG_SPIRV: return BIT_SPIRV;
            default: return 0;
        }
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

        public int spirvWordCount() {
            return ShaderUniforms.readU32(bytes, offset + 12);
        }

        public boolean has(int lang) {
            final int bit = langBit(lang);
            return bit != 0 && (languageMask() & bit) != 0;
        }

        public String sksl() { return readSlot(BIT_SKSL, 0); }
        public String glslEs300() { return readSlot(BIT_GLSL_ES300, 1); }
        public String wgsl() { return readSlot(BIT_WGSL, 2); }
        public String msl() { return readSlot(BIT_MSL, 3); }
        public String hlsl() { return readSlot(BIT_HLSL, 4); }

        /** Zero-copy read-only little-endian ByteBuffer view over the attached SPIR-V words, or {@code null}. */
        public ByteBuffer spirvByteBuffer() {
            if ((languageMask() & BIT_SPIRV) == 0) return null;
            final int wc = spirvWordCount();
            return ByteBuffer.wrap(bytes, offset + (HEADER_WORDS << 2), wc << 2).slice().asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN);
        }

        /** Decoded SPIR-V 32-bit word array, or {@code null} if not attached. */
        public int[] spirvWords() {
            if ((languageMask() & BIT_SPIRV) == 0) return null;
            final int wc = spirvWordCount();
            final int[] out = new int[wc];
            for (int i = 0; i < wc; i++) {
                out[i] = ShaderUniforms.readU32(bytes, offset + ((HEADER_WORDS + i) << 2));
            }
            return out;
        }

        public String forLanguage(int lang) {
            switch (lang) {
                case LANG_SKSL: return sksl();
                case LANG_GLSL_ES300: return glslEs300();
                case LANG_WGSL: return wgsl();
                case LANG_MSL: return msl();
                case LANG_HLSL: return hlsl();
                case LANG_SPIRV:
                default:
                    return null;
            }
        }

        private String readSlot(int bit, int slot) {
            if ((languageMask() & bit) == 0) return null;
            final int packBase = offset + ((HEADER_WORDS + spirvWordCount()) << 2);
            int off = packBase + (TEXT_TARGETS << 2);
            for (int i = 0; i < slot; i++) {
                off += ShaderUniforms.readU32(bytes, packBase + i * 4);
            }
            final int len = ShaderUniforms.readU32(bytes, packBase + slot * 4);
            return new String(bytes, off, len, StandardCharsets.UTF_8);
        }
    }

    /** Validates {@code bytes[offset .. offset + length)} against Rust {@code ShaderSource::validate}. */
    public static boolean validate(byte[] bytes, int offset, int length) {
        if (bytes == null || offset < 0 || length < (HEADER_WORDS + TEXT_TARGETS) << 2 || offset > bytes.length - length || (length & 3) != 0) {
            return false;
        }
        final int wordCount = length >>> 2;
        final int mask = ShaderUniforms.readU32(bytes, offset + 8);
        if (mask == 0 || (mask & ~ALL_LANG_MASK) != 0) return false;

        final int spirvWc = ShaderUniforms.readU32(bytes, offset + 12);
        if ((mask & BIT_SPIRV) != 0) {
            if (spirvWc < SPIRV_MIN_WORDS || spirvWc > MAX_SPIRV_WORDS) return false;
        } else if (spirvWc != 0) {
            return false;
        }

        final int packWordOffset = HEADER_WORDS + spirvWc;
        if (wordCount < packWordOffset + TEXT_TARGETS) return false;

        if (spirvWc > 0) {
            if (validateSpirvBytes(bytes, offset + (HEADER_WORDS << 2), spirvWc << 2) != null) return false;
        }

        final int packBase = offset + (packWordOffset << 2);
        long totalBytes = 0L;
        for (int i = 0; i < TEXT_TARGETS; i++) {
            final int l = ShaderUniforms.readU32(bytes, packBase + (i << 2));
            if (l < 0 || l > MAX_SOURCE_BYTES) return false;
            totalBytes += l;
        }
        final long payloadWords = (totalBytes + 3L) >>> 2;
        if (wordCount != (long) packWordOffset + TEXT_TARGETS + payloadWords) return false;

        final int payloadStart = packBase + (TEXT_TARGETS << 2);
        final int padStart = payloadStart + (int) totalBytes;
        final int end = offset + length;
        for (int p = padStart; p < end; p++) {
            if (bytes[p] != 0) return false;
        }

        int off = payloadStart;
        for (int idx = 0; idx < TEXT_TARGETS; idx++) {
            final int l = ShaderUniforms.readU32(bytes, packBase + (idx << 2));
            if ((mask & SLOT_BITS[idx]) != 0) {
                if (!Utf8.isValid(bytes, off, l)) return false;
                if (validateUtf8Bytes(SLOT_LANGS[idx], bytes, off, off + l) != null) return false;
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
        private String hlsl;
        private int[] spirv;
        private boolean invalidSpirv;

        public Builder sksl(String src) { this.sksl = src; return this; }
        public Builder glslEs300(String src) { this.glslEs300 = src; return this; }
        public Builder wgsl(String src) { this.wgsl = src; return this; }
        public Builder msl(String src) { this.msl = src; return this; }
        public Builder hlsl(String src) { this.hlsl = src; return this; }

        public Builder spirv(int[] words) {
            this.spirv = words;
            this.invalidSpirv = false;
            return this;
        }

        public Builder spirvBytes(byte[] bytes) {
            if (bytes == null) {
                this.spirv = null;
                this.invalidSpirv = false;
                return this;
            }
            if (validateSpirvBytes(bytes, 0, bytes.length) != null) {
                this.spirv = null;
                this.invalidSpirv = true;
                return this;
            }
            final int wc = bytes.length >>> 2;
            final int[] words = new int[wc];
            for (int i = 0; i < wc; i++) {
                words[i] = ShaderUniforms.readU32(bytes, i << 2);
            }
            this.spirv = words;
            this.invalidSpirv = false;
            return this;
        }

        /** Encodes canonical wire bytes, or returns {@code null} if empty or invalid. */
        public byte[] encode() {
            if (invalidSpirv) return null;
            int mask = 0;
            int spirvWc = 0;
            if (spirv != null) {
                if (validateSpirvWords(spirv) != null) return null;
                mask |= BIT_SPIRV;
                spirvWc = spirv.length;
            }

            final byte[][] parts = new byte[TEXT_TARGETS][];
            final String[] texts = {sksl, glslEs300, wgsl, msl, hlsl};
            int totalBytes = 0;
            for (int i = 0; i < TEXT_TARGETS; i++) {
                final String text = texts[i];
                if (text != null) {
                    if (text.isEmpty()) return null;
                    final int len;
                    try {
                        len = Utf8.encodedLength(text);
                    } catch (RuntimeException e) {
                        return null;
                    }
                    if (len > MAX_SOURCE_BYTES) return null;
                    final byte[] enc = new byte[len];
                    Utf8.encode(text, enc, 0);
                    if (validateUtf8Bytes(SLOT_LANGS[i], enc, 0, len) != null) return null;
                    parts[i] = enc;
                    mask |= SLOT_BITS[i];
                    totalBytes += len;
                }
            }
            if (mask == 0) return null;
            final int packWordOffset = HEADER_WORDS + spirvWc;
            final int payloadWords = (totalBytes + 3) >>> 2;
            final byte[] out = new byte[(packWordOffset + TEXT_TARGETS + payloadWords) << 2];
            final ByteBuffer bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN);
            bb.putInt(8, mask);
            bb.putInt(12, spirvWc);
            for (int i = 0; i < spirvWc; i++) {
                bb.putInt((HEADER_WORDS + i) << 2, spirv[i]);
            }
            final int packBase = packWordOffset << 2;
            int off = packBase + (TEXT_TARGETS << 2);
            for (int i = 0; i < TEXT_TARGETS; i++) {
                final int len = parts[i] == null ? 0 : parts[i].length;
                bb.putInt(packBase + i * 4, len);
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
