package io.github.nativeview.modules.textinput;

import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.textinput.generated.NvTextInputSpansPolicy;
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

/**
 * Immutable decoder, canonical encoder, and UTF-8-to-UTF-16 range clamper for
 * {@code nv.res.text_input_spans} flat resources, shared by Android Views and Jetpack Compose.
 *
 * <p>Wire layout (little-endian {@code u32} words):
 * <ul>
 *   <li>Header (3 words): {@code [count, hash_lo, hash_hi]} where {@code hash} is
 *       {@code xxh64(payloadBytes, TextInput.SPANS_RESOURCE_KIND)}.</li>
 *   <li>Per-span entry (5 words): {@code [start_byte, end_byte, color_rgba, background_rgba,
 *       font_weight | (flags << 16)]}.</li>
 * </ul>
 */
public final class NvTextInputSpans {
    /** Resource kind key for {@code nv.res.text_input_spans}. */
    public static final Key64 KIND = TextInput.SPANS_RESOURCE_KIND;
    /** Number of little-endian 32-bit words in the resource header. */
    public static final int HEADER_WORDS = NvTextInputSpansPolicy.TEXT_INPUT_SPANS_HEADER_WORDS;
    /** Number of little-endian 32-bit words per span entry. */
    public static final int ENTRY_WORDS = NvTextInputSpansPolicy.TEXT_INPUT_SPAN_ENTRY_WORDS;
    /** Maximum valid explicit CSS font weight ({@code 0} = inherit, {@code 1..=1000} = explicit). */
    public static final int MAX_FONT_WEIGHT = NvTextInputSpansPolicy.MAX_TEXT_INPUT_SPAN_FONT_WEIGHT;

    /** Maximum span count permitted by {@link NvTextInputSpansPolicy}. */
    public static final int MAX_SPANS = NvTextInputSpansPolicy.MAX_TEXT_INPUT_SPANS;
    /** Maximum valid byte length of an encoded {@code nv.res.text_input_spans} payload. */
    public static final int MAX_BYTES = (HEADER_WORDS + MAX_SPANS * ENTRY_WORDS) * 4;
    /** Italic / oblique slant style flag. */
    public static final int FLAG_ITALIC = NvTextInputSpansPolicy.TEXT_INPUT_SPAN_FLAG_ITALIC;
    /** Baseline underline decoration flag. */
    public static final int FLAG_UNDERLINE = NvTextInputSpansPolicy.TEXT_INPUT_SPAN_FLAG_UNDERLINE;
    /** Horizontal strikethrough decoration flag. */
    public static final int FLAG_STRIKETHROUGH = NvTextInputSpansPolicy.TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH;
    /** Monospace font family flag. */
    public static final int FLAG_MONOSPACE = NvTextInputSpansPolicy.TEXT_INPUT_SPAN_FLAG_MONOSPACE;
    /** Bitmask of all valid style flags. */
    public static final int KNOWN_FLAGS_MASK =
            FLAG_ITALIC | FLAG_UNDERLINE | FLAG_STRIKETHROUGH | FLAG_MONOSPACE;

    private static final Span[] EMPTY_SPANS = new Span[0];

    /** One decoded styled UTF-8 byte span. */
    public static final class Span {
        /** Inclusive UTF-8 byte start offset (unsigned 32-bit). */
        public final int startByte;
        /** Exclusive UTF-8 byte end offset (unsigned 32-bit, strictly {@code > startByte}). */
        public final int endByte;
        /** Packed little-endian RGBA foreground color ({@code 0} = inherit). */
        public final int colorRgba;
        /** Packed little-endian RGBA background highlight color ({@code 0} = none). */
        public final int backgroundRgba;
        /** Explicit CSS font weight ({@code 0} = inherit, {@code 1..=1000} = explicit). */
        public final int fontWeight;
        /** Inline style/decoration flags ({@link #KNOWN_FLAGS_MASK}). */
        public final int flags;

        public Span(int startByte, int endByte, int colorRgba, int backgroundRgba, int fontWeight, int flags) {
            this.startByte = startByte;
            this.endByte = endByte;
            this.colorRgba = colorRgba;
            this.backgroundRgba = backgroundRgba;
            this.fontWeight = fontWeight;
            this.flags = flags;
        }

        public boolean isItalic() {
            return (flags & FLAG_ITALIC) != 0;
        }

        public boolean isUnderline() {
            return (flags & FLAG_UNDERLINE) != 0;
        }

        public boolean isStrikethrough() {
            return (flags & FLAG_STRIKETHROUGH) != 0;
        }

        public boolean isMonospace() {
            return (flags & FLAG_MONOSPACE) != 0;
        }

        /** Returns {@code true} when foreground color has non-zero alpha (not inherited). */
        public boolean hasColor() {
            return (colorRgba >>> 24) != 0;
        }

        /** Returns {@code true} when background color has non-zero alpha (visible highlight). */
        public boolean hasBackground() {
            return (backgroundRgba >>> 24) != 0;
        }

        /** Returns {@code true} when at least one visual style attribute is set. */
        public boolean hasStyle() {
            return hasColor() || hasBackground() || fontWeight != 0 || flags != 0;
        }

        /** Android packed ARGB foreground color ({@code 0} when inherited / alpha == 0). */
        public int colorArgb() {
            return hasColor() ? rgbaToArgb(colorRgba) : 0;
        }

        /** Android packed ARGB background color ({@code 0} when transparent / alpha == 0). */
        public int backgroundArgb() {
            return hasBackground() ? rgbaToArgb(backgroundRgba) : 0;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Span)) return false;
            final Span that = (Span) o;
            return startByte == that.startByte
                    && endByte == that.endByte
                    && colorRgba == that.colorRgba
                    && backgroundRgba == that.backgroundRgba
                    && fontWeight == that.fontWeight
                    && flags == that.flags;
        }

        @Override
        public int hashCode() {
            int h = startByte;
            h = 31 * h + endByte;
            h = 31 * h + colorRgba;
            h = 31 * h + backgroundRgba;
            h = 31 * h + fontWeight;
            h = 31 * h + flags;
            return h;
        }
    }

    /** Zero-allocation callback invoked for each non-empty clamped UTF-16 span range. */
    @FunctionalInterface
    public interface ClampedSpanConsumer {
        void accept(Span span, int utf16Start, int utf16End);
    }

    private final long contentHash;
    private final Span[] spans;

    private NvTextInputSpans(long contentHash, Span[] spans) {
        this.contentHash = contentHash;
        this.spans = spans;
    }

    /** Deterministic 64-bit {@code XXH64} content hash from the resource header. */
    public long contentHash() {
        return contentHash;
    }

    /** Number of decoded canonical spans. */
    public int size() {
        return spans.length;
    }

    /** Returns {@code true} when zero spans are present. */
    public boolean isEmpty() {
        return spans.length == 0;
    }

    /** Returns span at {@code index}. */
    public Span get(int index) {
        return spans[index];
    }

    /** Returns an unmodifiable list view over the decoded spans. */
    public List<Span> spans() {
        return Collections.unmodifiableList(Arrays.asList(spans));
    }

    /** Converts packed little-endian wire RGBA ({@code [r, g, b, a]}) to Android packed ARGB. */
    public static int rgbaToArgb(int rgba) {
        final int r = rgba & 0xFF;
        final int g = (rgba >>> 8) & 0xFF;
        final int b = (rgba >>> 16) & 0xFF;
        final int a = (rgba >>> 24) & 0xFF;
        return (a << 24) | (r << 16) | (g << 8) | b;
    }

    /** Packs 8-bit sRGB channels into wire little-endian RGBA {@code u32}. */
    public static int packRgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    /** Decodes and validates a {@code nv.res.text_input_spans} byte array, or returns {@code null} if invalid. */
    public static NvTextInputSpans decode(byte[] bytes) {
        if (bytes == null) return null;
        return decode(bytes, 0, bytes.length);
    }

    /** Decodes and validates {@code buf}'s remaining bytes without mutating its position, or returns {@code null}. */
    public static NvTextInputSpans decode(ByteBuffer buf) {
        if (buf == null) return null;
        final int len = buf.remaining();
        if (len < HEADER_WORDS * 4 || (len % 4) != 0 || len > MAX_BYTES) {
            return null;
        }
        if (buf.hasArray()) {
            return decode(buf.array(), buf.arrayOffset() + buf.position(), len);
        }
        final byte[] copy = new byte[len];
        buf.duplicate().get(copy);
        return decode(copy, 0, len);
    }

    /** Decodes and validates {@code bytes[offset .. offset + length)}, returning {@code null} if malformed. */
    public static NvTextInputSpans decode(byte[] bytes, int offset, int length) {
        if (bytes == null || offset < 0 || length < HEADER_WORDS * 4 || length > MAX_BYTES
                || offset > bytes.length - length || (length % 4) != 0) {
            return null;
        }
        final int wordCount = length >>> 2;
        final int count = readU32(bytes, offset);
        if (count < 0 || count > MAX_SPANS) {
            return null;
        }
        final int expectedWords = HEADER_WORDS + count * ENTRY_WORDS;
        if (wordCount != expectedWords) {
            return null;
        }

        final long storedHash = readU64(bytes, offset + 4);
        final Span[] decoded = count == 0 ? EMPTY_SPANS : new Span[count];
        int prevEnd = 0;
        for (int i = 0; i < count; i++) {
            final int base = offset + ((HEADER_WORDS + i * ENTRY_WORDS) << 2);
            final int startByte = readU32(bytes, base);
            final int endByte = readU32(bytes, base + 4);
            final int colorRgba = readU32(bytes, base + 8);
            final int backgroundRgba = readU32(bytes, base + 12);
            final int styleWord = readU32(bytes, base + 16);
            final int fontWeight = styleWord & 0xFFFF;
            final int flags = (styleWord >>> 16) & 0xFFFF;
            if (Integer.compareUnsigned(startByte, endByte) >= 0
                    || (i > 0 && Integer.compareUnsigned(startByte, prevEnd) < 0)
                    || fontWeight > MAX_FONT_WEIGHT
                    || (flags & ~KNOWN_FLAGS_MASK) != 0) {
                return null;
            }
            prevEnd = endByte;
            decoded[i] = new Span(startByte, endByte, colorRgba, backgroundRgba, fontWeight, flags);
        }

        final long expectedHash = Xxh64.hash(bytes, offset + 12, length - 12, KIND.value());
        if (storedHash != expectedHash) {
            return null;
        }
        return new NvTextInputSpans(storedHash, decoded);
    }

    /**
     * Canonicalizes and encodes {@code spans} into canonical {@code nv.res.text_input_spans}
     * little-endian wire bytes (matching Rust {@code TextInputSpans::from_spans} + {@code write_words}).
     */
    public static byte[] encode(List<Span> spans) {
        final List<Span> sorted = new ArrayList<>();
        if (spans != null) {
            for (Span s : spans) {
                if (s == null || Integer.compareUnsigned(s.startByte, s.endByte) >= 0) continue;
                final int weight = Math.min(Math.max(s.fontWeight, 0), MAX_FONT_WEIGHT);
                final int flags = s.flags & KNOWN_FLAGS_MASK;
                sorted.add(new Span(s.startByte, s.endByte, s.colorRgba, s.backgroundRgba, weight, flags));
            }
        }
        sorted.sort((a, b) -> {
            final int c = Integer.compareUnsigned(a.startByte, b.startByte);
            return c != 0 ? c : Integer.compareUnsigned(a.endByte, b.endByte);
        });
        final List<Span> canonical = new ArrayList<>(Math.min(sorted.size(), MAX_SPANS));
        int prevEnd = 0;
        for (Span s : sorted) {
            if (canonical.size() >= MAX_SPANS) break;
            if (!canonical.isEmpty() && Integer.compareUnsigned(s.startByte, prevEnd) < 0) continue;
            canonical.add(s);
            prevEnd = s.endByte;
        }

        final int count = canonical.size();
        final byte[] out = new byte[(HEADER_WORDS + count * ENTRY_WORDS) << 2];
        writeU32(out, 0, count);
        for (int i = 0; i < count; i++) {
            final Span s = canonical.get(i);
            final int base = (HEADER_WORDS + i * ENTRY_WORDS) << 2;
            writeU32(out, base, s.startByte);
            writeU32(out, base + 4, s.endByte);
            writeU32(out, base + 8, s.colorRgba);
            writeU32(out, base + 12, s.backgroundRgba);
            writeU32(out, base + 16, (s.fontWeight & 0xFFFF) | ((s.flags & 0xFFFF) << 16));
        }
        final long hash = Xxh64.hash(out, 12, out.length - 12, KIND.value());
        writeU32(out, 4, (int) hash);
        writeU32(out, 8, (int) (hash >>> 32));
        return out;
    }

    /**
     * Clamps a UTF-8 byte range {@code [startByte, endByte)} to a valid UTF-16 char range
     * {@code [utf16Start, utf16End)} inside {@code text}, matching Rust {@code clamp_span_to_text}:
     * rounds {@code startByte} up to the next code-point boundary and {@code endByte} down to the
     * previous code-point boundary without ever splitting a UTF-16 surrogate pair.
     *
     * @return a 2-element array {@code {utf16Start, utf16End}} when non-empty, else {@code null}.
     */
    public static int[] clampUtf8ToUtf16Range(CharSequence text, int startByte, int endByte) {
        if (text == null) return null;
        final int n = text.length();
        final long targetStart = startByte & 0xFFFFFFFFL;
        final long targetEnd = endByte & 0xFFFFFFFFL;
        if (n == 0 || targetStart >= targetEnd) return null;

        long bytePos = 0L;
        int u16Pos = 0;
        int u16Start = -1;
        int u16End = 0;

        while (u16Pos < n) {
            if (u16Start < 0 && bytePos >= targetStart) {
                u16Start = u16Pos;
            }
            if (bytePos <= targetEnd) {
                u16End = u16Pos;
            }
            if (bytePos >= targetEnd) {
                break;
            }
            final char c = text.charAt(u16Pos);
            if (c < 0x80) {
                u16Pos += 1;
                bytePos += 1;
            } else if (c < 0x800) {
                u16Pos += 1;
                bytePos += 2;
            } else if (Character.isHighSurrogate(c)
                    && u16Pos + 1 < n
                    && Character.isLowSurrogate(text.charAt(u16Pos + 1))) {
                u16Pos += 2;
                bytePos += 4;
            } else {
                u16Pos += 1;
                bytePos += 3;
            }
        }
        if (u16Start < 0 && bytePos >= targetStart) {
            u16Start = u16Pos;
        }
        if (bytePos <= targetEnd) {
            u16End = u16Pos;
        }
        return (u16Start >= 0 && u16Start < u16End) ? new int[] { u16Start, u16End } : null;
    }

    /**
     * Visits every span whose clamped UTF-16 range inside {@code text} is non-empty in a single
     * O(text.length + spans.size) linear pass (identical semantics to {@link #clampUtf8ToUtf16Range}).
     */
    public void forEachClamped(CharSequence text, ClampedSpanConsumer consumer) {
        if (text == null || consumer == null || spans.length == 0) return;
        final int n = text.length();
        if (n == 0) return;

        long bytePos = 0L;
        int u16Pos = 0;

        for (Span span : spans) {
            final long targetStart = span.startByte & 0xFFFFFFFFL;
            final long targetEnd = span.endByte & 0xFFFFFFFFL;

            while (u16Pos < n && bytePos < targetStart) {
                final char c = text.charAt(u16Pos);
                if (c < 0x80) {
                    u16Pos += 1;
                    bytePos += 1;
                } else if (c < 0x800) {
                    u16Pos += 1;
                    bytePos += 2;
                } else if (Character.isHighSurrogate(c)
                        && u16Pos + 1 < n
                        && Character.isLowSurrogate(text.charAt(u16Pos + 1))) {
                    u16Pos += 2;
                    bytePos += 4;
                } else {
                    u16Pos += 1;
                    bytePos += 3;
                }
            }
            if (bytePos < targetStart) {
                // Reached end of text before targetStart; all later spans are even further right.
                break;
            }
            final int u16Start = u16Pos;
            int u16End = bytePos <= targetEnd ? u16Pos : -1;

            while (u16Pos < n && bytePos < targetEnd) {
                final char c = text.charAt(u16Pos);
                final int stepU16;
                final int stepUtf8;
                if (c < 0x80) {
                    stepU16 = 1;
                    stepUtf8 = 1;
                } else if (c < 0x800) {
                    stepU16 = 1;
                    stepUtf8 = 2;
                } else if (Character.isHighSurrogate(c)
                        && u16Pos + 1 < n
                        && Character.isLowSurrogate(text.charAt(u16Pos + 1))) {
                    stepU16 = 2;
                    stepUtf8 = 4;
                } else {
                    stepU16 = 1;
                    stepUtf8 = 3;
                }
                u16Pos += stepU16;
                bytePos += stepUtf8;
                if (bytePos <= targetEnd) {
                    u16End = u16Pos;
                }
            }

            if (u16End > u16Start) {
                consumer.accept(span, u16Start, u16End);
            }
        }
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof NvTextInputSpans)) return false;
        final NvTextInputSpans that = (NvTextInputSpans) o;
        return contentHash == that.contentHash && Arrays.equals(spans, that.spans);
    }

    @Override
    public int hashCode() {
        return 31 * Long.hashCode(contentHash) + Arrays.hashCode(spans);
    }

    private static int readU32(byte[] b, int off) {
        return (b[off] & 0xFF)
                | ((b[off + 1] & 0xFF) << 8)
                | ((b[off + 2] & 0xFF) << 16)
                | ((b[off + 3] & 0xFF) << 24);
    }

    private static long readU64(byte[] b, int off) {
        return (readU32(b, off) & 0xFFFFFFFFL) | ((long) readU32(b, off + 4) << 32);
    }

    private static void writeU32(byte[] b, int off, int v) {
        b[off] = (byte) v;
        b[off + 1] = (byte) (v >>> 8);
        b[off + 2] = (byte) (v >>> 16);
        b[off + 3] = (byte) (v >>> 24);
    }
}
