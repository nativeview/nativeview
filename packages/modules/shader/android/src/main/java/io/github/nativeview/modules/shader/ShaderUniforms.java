package io.github.nativeview.modules.shader;

import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.shader.generated.NvShaderPolicy;
import io.github.nativeview.modules.shader.generated.NvShaderTables;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Zero-copy decoder and canonical encoder for {@code nv.res.shader_uniforms} flat resources
 * (matching Rust {@code ShaderUniforms::validate} and {@code ShaderUniforms::write_words}).
 */
public final class ShaderUniforms {
    public static final Key64 KIND = NvShaderTables.Shader.UNIFORMS_RESOURCE_KIND;
    public static final int MAX_UNIFORMS = NvShaderPolicy.MAX_SHADER_UNIFORMS;
    public static final int MAX_NAME_BYTES = NvShaderPolicy.MAX_UNIFORM_NAME_BYTES;

    public static final int TAG_FLOAT = 1;
    public static final int TAG_VEC2 = 2;
    public static final int TAG_VEC3 = 3;
    public static final int TAG_VEC4 = 4;
    public static final int TAG_COLOR = 5;
    public static final int TAG_INT = 6;

    private static final int NEG_ZERO_BITS = Float.floatToRawIntBits(-0.0f);

    private ShaderUniforms() {}

    /** Canonicalizes a float for uniform storage: non-finite values and {@code -0.0f} become {@code +0.0f}. */
    public static float sanitizeF32(float value) {
        if (!Float.isFinite(value) || value == 0.0f) {
            return 0.0f;
        }
        return value;
    }

    /** Returns {@code true} when {@code name} matches {@code [A-Za-z_][A-Za-z0-9_]*} within {@link #MAX_NAME_BYTES}. */
    public static boolean isValidName(String name) {
        if (name == null) return false;
        final int len = name.length();
        if (len == 0 || len > MAX_NAME_BYTES) return false;
        final char first = name.charAt(0);
        if (!isAsciiAlpha(first) && first != '_') return false;
        for (int i = 1; i < len; i++) {
            final char c = name.charAt(i);
            if (!isAsciiAlpha(c) && !isAsciiDigit(c) && c != '_') return false;
        }
        return true;
    }

    /** Packs 8-bit sRGB channels into wire {@code ColorRgba} little-endian {@code u32}. */
    public static int packRgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    public static int packRgb(int r, int g, int b) {
        return packRgba(r, g, b, 255);
    }

    /** Zero-allocation visitor receiving decoded uniform entries from {@link View#forEach}. */
    public interface Visitor {
        void onUniform(
                long nameHash,
                String name,
                int tag,
                float f0,
                float f1,
                float f2,
                float f3,
                int intOrRgba);
    }

    /** Zero-copy validated view over a canonical {@code nv.res.shader_uniforms} byte slice. */
    public static final class View {
        private final byte[] bytes;
        private final int offset;
        private final int length;

        private View(byte[] bytes, int offset, int length) {
            this.bytes = bytes;
            this.offset = offset;
            this.length = length;
        }

        /** Validates {@code bytes} and returns a zero-copy {@link View}, or {@code null} if malformed. */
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

        public int size() {
            return readU32(bytes, offset + 8);
        }

        public boolean isEmpty() {
            return size() == 0;
        }

        public long contentHash() {
            return readU64(bytes, offset);
        }

        public byte[] bytes() {
            return Arrays.copyOfRange(bytes, offset, offset + length);
        }

        /** Iterates every entry in canonical sorted order. */
        public void forEach(Visitor visitor) {
            final int count = size();
            int pos = 3;
            for (int i = 0; i < count; i++) {
                final int base = offset + (pos << 2);
                final long hash = readU64(bytes, base);
                final int tag = readU32(bytes, base + 8);
                final int valPos = pos + 3;
                final int valWords = valueWordCount(tag);
                final int nameLenPos = valPos + valWords;
                final int nameLen = readU32(bytes, offset + (nameLenPos << 2));
                final int nameOff = offset + ((nameLenPos + 1) << 2);
                final String name = new String(bytes, nameOff, nameLen, StandardCharsets.US_ASCII);
                final int vb = offset + (valPos << 2);
                float f0 = 0f, f1 = 0f, f2 = 0f, f3 = 0f;
                int intOrRgba = 0;
                switch (tag) {
                    case TAG_FLOAT:
                        f0 = Float.intBitsToFloat(readU32(bytes, vb));
                        break;
                    case TAG_VEC2:
                        f0 = Float.intBitsToFloat(readU32(bytes, vb));
                        f1 = Float.intBitsToFloat(readU32(bytes, vb + 4));
                        break;
                    case TAG_VEC3:
                        f0 = Float.intBitsToFloat(readU32(bytes, vb));
                        f1 = Float.intBitsToFloat(readU32(bytes, vb + 4));
                        f2 = Float.intBitsToFloat(readU32(bytes, vb + 8));
                        break;
                    case TAG_VEC4:
                        f0 = Float.intBitsToFloat(readU32(bytes, vb));
                        f1 = Float.intBitsToFloat(readU32(bytes, vb + 4));
                        f2 = Float.intBitsToFloat(readU32(bytes, vb + 8));
                        f3 = Float.intBitsToFloat(readU32(bytes, vb + 12));
                        break;
                    case TAG_COLOR:
                    case TAG_INT:
                        intOrRgba = readU32(bytes, vb);
                        break;
                    default:
                        break;
                }
                visitor.onUniform(hash, name, tag, f0, f1, f2, f3, intOrRgba);
                pos = nameLenPos + 1 + ((nameLen + 3) >>> 2);
            }
        }

        /** Returns the byte offset of the entry header matching {@code targetHash} (and optional {@code exactName}), or {@code -1}. */
        private int findEntryByteOffset(long targetHash, String exactName) {
            final int count = size();
            int pos = 3;
            for (int i = 0; i < count; i++) {
                final int base = offset + (pos << 2);
                final long hash = readU64(bytes, base);
                final int tag = readU32(bytes, base + 8);
                final int valWords = valueWordCount(tag);
                final int nameLenPos = pos + 3 + valWords;
                final int nameLen = readU32(bytes, offset + (nameLenPos << 2));
                final int nameOff = offset + ((nameLenPos + 1) << 2);
                pos = nameLenPos + 1 + ((nameLen + 3) >>> 2);

                final int cmp = Long.compareUnsigned(hash, targetHash);
                if (cmp < 0) continue;
                if (cmp > 0) return -1;
                if (exactName == null || matchesAscii(bytes, nameOff, nameLen, exactName)) {
                    return base;
                }
            }
            return -1;
        }

        public boolean contains(String name) {
            return name != null && findEntryByteOffset(Xxh64.constId(name), name) >= 0;
        }

        public float floatByHashOr(long hash, float def) {
            final int base = findEntryByteOffset(hash, null);
            if (base < 0 || readU32(bytes, base + 8) != TAG_FLOAT) return def;
            return Float.intBitsToFloat(readU32(bytes, base + 12));
        }

        public int intByHashOr(long hash, int def) {
            final int base = findEntryByteOffset(hash, null);
            if (base < 0 || readU32(bytes, base + 8) != TAG_INT) return def;
            return readU32(bytes, base + 12);
        }

        public void vec2ByHashOr(long hash, float[] out, float defX, float defY) {
            final int base = findEntryByteOffset(hash, null);
            if (base < 0 || readU32(bytes, base + 8) != TAG_VEC2) {
                out[0] = defX;
                out[1] = defY;
                return;
            }
            out[0] = Float.intBitsToFloat(readU32(bytes, base + 12));
            out[1] = Float.intBitsToFloat(readU32(bytes, base + 16));
        }

        /** Reads a {@link #TAG_COLOR} or {@link #TAG_VEC4} uniform into {@code out[0..3]}, else writes {@code defaultRgba}. */
        public void rgbaByHashOr(long hash, float[] out, int defaultRgba) {
            final int base = findEntryByteOffset(hash, null);
            if (base >= 0) {
                final int tag = readU32(bytes, base + 8);
                if (tag == TAG_COLOR) {
                    final int c = readU32(bytes, base + 12);
                    unpackRgbaF32(c, out);
                    return;
                }
                if (tag == TAG_VEC4) {
                    out[0] = Float.intBitsToFloat(readU32(bytes, base + 12));
                    out[1] = Float.intBitsToFloat(readU32(bytes, base + 16));
                    out[2] = Float.intBitsToFloat(readU32(bytes, base + 20));
                    out[3] = Float.intBitsToFloat(readU32(bytes, base + 24));
                    return;
                }
            }
            unpackRgbaF32(defaultRgba, out);
        }
    }

    /** Validates {@code bytes[offset .. offset + length)} against Rust {@code ShaderUniforms::validate}. */
    public static boolean validate(byte[] bytes, int offset, int length) {
        if (bytes == null || offset < 0 || length < 12 || offset > bytes.length - length || (length & 3) != 0) {
            return false;
        }
        final int wordCount = length >>> 2;
        final int count = readU32(bytes, offset + 8);
        if (count < 0 || count > MAX_UNIFORMS) {
            return false;
        }
        int pos = 3;
        boolean hasPrev = false;
        long prevHash = 0L;
        int prevNameOff = 0;
        int prevNameLen = 0;

        for (int i = 0; i < count; i++) {
            if (pos + 3 > wordCount) return false;
            final int base = offset + (pos << 2);
            final long hash = readU64(bytes, base);
            final int tag = readU32(bytes, base + 8);
            pos += 3;

            final int valWords;
            final boolean isFloat;
            switch (tag) {
                case TAG_FLOAT:
                    valWords = 1;
                    isFloat = true;
                    break;
                case TAG_VEC2:
                    valWords = 2;
                    isFloat = true;
                    break;
                case TAG_VEC3:
                    valWords = 3;
                    isFloat = true;
                    break;
                case TAG_VEC4:
                    valWords = 4;
                    isFloat = true;
                    break;
                case TAG_COLOR:
                case TAG_INT:
                    valWords = 1;
                    isFloat = false;
                    break;
                default:
                    return false;
            }
            if (pos + valWords > wordCount) return false;
            if (isFloat) {
                for (int k = 0; k < valWords; k++) {
                    final int bits = readU32(bytes, offset + ((pos + k) << 2));
                    if (!Float.isFinite(Float.intBitsToFloat(bits)) || bits == NEG_ZERO_BITS) {
                        return false;
                    }
                }
            }
            pos += valWords;

            if (pos >= wordCount) return false;
            final int nameLen = readU32(bytes, offset + (pos << 2));
            if (nameLen <= 0 || nameLen > MAX_NAME_BYTES) return false;
            final int paddedWords = (nameLen + 3) >>> 2;
            pos += 1;
            if (pos + paddedWords > wordCount) return false;

            final int nameOff = offset + (pos << 2);
            final int padStart = nameOff + nameLen;
            final int padEnd = offset + ((pos + paddedWords) << 2);
            for (int p = padStart; p < padEnd; p++) {
                if (bytes[p] != 0) return false;
            }
            if (!isValidNameBytes(bytes, nameOff, nameLen)) return false;
            final long computedHash = Xxh64.hash(bytes, nameOff, nameLen, 0L);
            if (computedHash != hash) return false;
            if (hasPrev) {
                final int cmp = Long.compareUnsigned(prevHash, hash);
                if (cmp > 0) return false;
                if (cmp == 0 && compareAscii(bytes, prevNameOff, prevNameLen, nameOff, nameLen) >= 0) {
                    return false;
                }
            }
            hasPrev = true;
            prevHash = hash;
            prevNameOff = nameOff;
            prevNameLen = nameLen;
            pos += paddedWords;
        }

        if (pos != wordCount) return false;
        final long storedHash = readU64(bytes, offset);
        final long expectedHash = Xxh64.hash(bytes, offset + 8, length - 8, KIND.value());
        return storedHash == expectedHash;
    }

    /** Fluent builder producing canonical {@code nv.res.shader_uniforms} wire bytes. */
    public static final class Builder {
        private static final class Entry {
            final long hash;
            final String name;
            final int tag;
            final float f0, f1, f2, f3;
            final int i0;

            Entry(String name, int tag, float f0, float f1, float f2, float f3, int i0) {
                this.hash = Xxh64.constId(name);
                this.name = name;
                this.tag = tag;
                this.f0 = sanitizeF32(f0);
                this.f1 = sanitizeF32(f1);
                this.f2 = sanitizeF32(f2);
                this.f3 = sanitizeF32(f3);
                this.i0 = i0;
            }
        }

        private final Map<String, Entry> map = new LinkedHashMap<>();

        public Builder setFloat(String name, float value) {
            return put(name, TAG_FLOAT, value, 0f, 0f, 0f, 0);
        }

        public Builder setVec2(String name, float x, float y) {
            return put(name, TAG_VEC2, x, y, 0f, 0f, 0);
        }

        public Builder setVec3(String name, float x, float y, float z) {
            return put(name, TAG_VEC3, x, y, z, 0f, 0);
        }

        public Builder setVec4(String name, float x, float y, float z, float w) {
            return put(name, TAG_VEC4, x, y, z, w, 0);
        }

        public Builder setColor(String name, int rgba) {
            return put(name, TAG_COLOR, 0f, 0f, 0f, 0f, rgba);
        }

        public Builder setColor(String name, int r, int g, int b, int a) {
            return setColor(name, packRgba(r, g, b, a));
        }

        public Builder setInt(String name, int value) {
            return put(name, TAG_INT, 0f, 0f, 0f, 0f, value);
        }

        private Builder put(String name, int tag, float f0, float f1, float f2, float f3, int i0) {
            if (!isValidName(name)) {
                throw new IllegalArgumentException("invalid uniform name: " + name);
            }
            if (!map.containsKey(name) && map.size() >= MAX_UNIFORMS) {
                throw new IllegalStateException("exceeds MAX_UNIFORMS=" + MAX_UNIFORMS);
            }
            map.put(name, new Entry(name, tag, f0, f1, f2, f3, i0));
            return this;
        }

        public byte[] encode() {
            final List<Entry> list = new ArrayList<>(map.values());
            list.sort((a, b) -> {
                final int cmp = Long.compareUnsigned(a.hash, b.hash);
                return cmp != 0 ? cmp : a.name.compareTo(b.name);
            });
            int totalWords = 3;
            for (Entry e : list) {
                totalWords += 3 + valueWordCount(e.tag) + 1 + ((e.name.length() + 3) >>> 2);
            }
            final byte[] out = new byte[totalWords << 2];
            final ByteBuffer bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN);
            bb.putInt(8, list.size());
            int pos = 3;
            for (Entry e : list) {
                final int base = pos << 2;
                bb.putLong(base, e.hash);
                bb.putInt(base + 8, e.tag);
                pos += 3;
                switch (e.tag) {
                    case TAG_FLOAT:
                        bb.putInt(pos << 2, Float.floatToRawIntBits(e.f0));
                        pos += 1;
                        break;
                    case TAG_VEC2:
                        bb.putInt(pos << 2, Float.floatToRawIntBits(e.f0));
                        bb.putInt((pos + 1) << 2, Float.floatToRawIntBits(e.f1));
                        pos += 2;
                        break;
                    case TAG_VEC3:
                        bb.putInt(pos << 2, Float.floatToRawIntBits(e.f0));
                        bb.putInt((pos + 1) << 2, Float.floatToRawIntBits(e.f1));
                        bb.putInt((pos + 2) << 2, Float.floatToRawIntBits(e.f2));
                        pos += 3;
                        break;
                    case TAG_VEC4:
                        bb.putInt(pos << 2, Float.floatToRawIntBits(e.f0));
                        bb.putInt((pos + 1) << 2, Float.floatToRawIntBits(e.f1));
                        bb.putInt((pos + 2) << 2, Float.floatToRawIntBits(e.f2));
                        bb.putInt((pos + 3) << 2, Float.floatToRawIntBits(e.f3));
                        pos += 4;
                        break;
                    case TAG_COLOR:
                    case TAG_INT:
                        bb.putInt(pos << 2, e.i0);
                        pos += 1;
                        break;
                    default:
                        break;
                }
                final int nameLen = e.name.length();
                bb.putInt(pos << 2, nameLen);
                pos += 1;
                final int nameOff = pos << 2;
                for (int i = 0; i < nameLen; i++) {
                    out[nameOff + i] = (byte) e.name.charAt(i);
                }
                pos += (nameLen + 3) >>> 2;
            }
            final long contentHash = Xxh64.hash(out, 8, out.length - 8, KIND.value());
            bb.putLong(0, contentHash);
            return out;
        }
    }

    public static void unpackRgbaF32(int rgba, float[] out) {
        final float inv = 1.0f / 255.0f;
        out[0] = (rgba & 0xFF) * inv;
        out[1] = ((rgba >>> 8) & 0xFF) * inv;
        out[2] = ((rgba >>> 16) & 0xFF) * inv;
        out[3] = ((rgba >>> 24) & 0xFF) * inv;
    }

    private static int valueWordCount(int tag) {
        switch (tag) {
            case TAG_VEC2: return 2;
            case TAG_VEC3: return 3;
            case TAG_VEC4: return 4;
            default: return 1;
        }
    }

    private static boolean isAsciiAlpha(int c) {
        return (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z');
    }

    private static boolean isAsciiDigit(int c) {
        return c >= '0' && c <= '9';
    }

    private static boolean isValidNameBytes(byte[] b, int off, int len) {
        if (len <= 0 || len > MAX_NAME_BYTES) return false;
        final int first = b[off] & 0xFF;
        if (!isAsciiAlpha(first) && first != '_') return false;
        for (int i = 1; i < len; i++) {
            final int c = b[off + i] & 0xFF;
            if (!isAsciiAlpha(c) && !isAsciiDigit(c) && c != '_') return false;
        }
        return true;
    }

    private static int compareAscii(byte[] b, int aOff, int aLen, int bOff, int bLen) {
        final int min = Math.min(aLen, bLen);
        for (int i = 0; i < min; i++) {
            final int diff = (b[aOff + i] & 0xFF) - (b[bOff + i] & 0xFF);
            if (diff != 0) return diff;
        }
        return aLen - bLen;
    }

    private static boolean matchesAscii(byte[] b, int off, int len, String name) {
        if (name.length() != len) return false;
        for (int i = 0; i < len; i++) {
            if ((b[off + i] & 0xFF) != name.charAt(i)) return false;
        }
        return true;
    }

    static int readU32(byte[] b, int off) {
        return (b[off] & 0xFF)
                | ((b[off + 1] & 0xFF) << 8)
                | ((b[off + 2] & 0xFF) << 16)
                | ((b[off + 3] & 0xFF) << 24);
    }

    static long readU64(byte[] b, int off) {
        return (readU32(b, off) & 0xFFFFFFFFL) | ((long) readU32(b, off + 4) << 32);
    }
}
