package io.github.nativeview.host;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.CharBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.CharsetDecoder;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Objects;
import java.util.function.Supplier;

/**
 * Labeled option list resource codec shared by option-picking controls (e.g.
 * {@code nv.res.select_options}, {@code nv.res.segmented_options}): a {@code u32} count, then per
 * option a flags word ({@link #FLAG_DISABLED}) and the value and label as {@code u32} byte length +
 * zero-padded UTF-8 words. Decoding is strict (canonical padding, exact length, valid UTF-8).
 */
public final class OptionList {
    private OptionList() {}

    public static final int FLAG_DISABLED = 1;

    /** One immutable decoded option. */
    public static final class Option {
        private final String value;
        private final String label;
        private final boolean disabled;

        public Option(String value, String label, boolean disabled) {
            this.value = value != null ? value : "";
            this.label = label != null ? label : "";
            this.disabled = disabled;
        }

        public String value() {
            return value;
        }

        public String label() {
            return label;
        }

        public boolean disabled() {
            return disabled;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Option)) return false;
            final Option other = (Option) o;
            return disabled == other.disabled && value.equals(other.value) && label.equals(other.label);
        }

        @Override
        public int hashCode() {
            return Objects.hash(value, label, disabled);
        }
    }

    /** Resource kind and decoding bounds for an option-list control (e.g. select, segmented control). */
    public static final class Spec {
        public final Key64 kind;
        public final int maxCount;
        public final int maxStrBytes;

        public Spec(Key64 kind, int maxCount, int maxStrBytes) {
            this.kind = Objects.requireNonNull(kind, "kind");
            this.maxCount = maxCount;
            this.maxStrBytes = maxStrBytes;
        }
    }

    /**
     * Reuses {@code prevOptions} when {@code prevResId == resId && reusable}, else decodes bytes
     * from {@code fetchBytes} (returning {@code null} when absent or wrong kind), falling back to
     * an empty list.
     */
    public static List<Option> resolveCached(
            List<Option> prevOptions,
            int prevResId,
            int resId,
            boolean reusable,
            Spec spec,
            Supplier<ByteBuffer> fetchBytes) {
        return resolveCached(prevOptions, prevResId, resId, reusable, spec.maxCount, spec.maxStrBytes, fetchBytes);
    }

    /** {@link #resolveCached(List, int, int, boolean, Spec, Supplier)} with explicit bounds. */
    public static List<Option> resolveCached(
            List<Option> prevOptions,
            int prevResId,
            int resId,
            boolean reusable,
            int maxCount,
            int maxStrBytes,
            Supplier<ByteBuffer> fetchBytes) {
        if (resId == 0) return Collections.emptyList();
        if (prevOptions != null && prevResId == resId && reusable) return prevOptions;
        final List<Option> decoded = decode(fetchBytes.get(), maxCount, maxStrBytes);
        return decoded != null ? decoded : Collections.emptyList();
    }

    /** Decodes the remaining bytes of {@code buf}, or {@code null} when malformed or over the limits. */
    public static List<Option> decode(ByteBuffer buf, int maxCount, int maxStrBytes) {
        if (buf == null) return null;
        final int rem = buf.remaining();
        if (rem < 4 || (rem & 3) != 0) return null;
        final ByteBuffer le = buf.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int base = le.position();
        final int totalWords = rem >>> 2;
        final int count = le.getInt(base);
        if (count < 0 || count > maxCount) return null;
        if (count == 0) return totalWords == 1 ? Collections.emptyList() : null;
        final CharsetDecoder utf8 = StandardCharsets.UTF_8
                .newDecoder()
                .onMalformedInput(CodingErrorAction.REPORT)
                .onUnmappableCharacter(CodingErrorAction.REPORT);
        final List<Option> out = new ArrayList<>(count);
        int pos = 1;
        for (int i = 0; i < count; i++) {
            if (pos >= totalWords) return null;
            final int flags = le.getInt(base + (pos << 2));
            if ((flags & ~FLAG_DISABLED) != 0) return null;
            pos++;
            final String value = readStrWords(le, base, totalWords, pos, maxStrBytes, utf8);
            if (value == null) return null;
            pos += 1 + ((le.getInt(base + (pos << 2)) + 3) >>> 2);
            final String label = readStrWords(le, base, totalWords, pos, maxStrBytes, utf8);
            if (label == null) return null;
            pos += 1 + ((le.getInt(base + (pos << 2)) + 3) >>> 2);
            out.add(new Option(value, label, (flags & FLAG_DISABLED) != 0));
        }
        if (pos != totalWords) return null;
        return Collections.unmodifiableList(out);
    }

    private static String readStrWords(
            ByteBuffer le, int base, int totalWords, int pos, int maxStrBytes, CharsetDecoder utf8) {
        if (pos >= totalWords) return null;
        final int byteLen = le.getInt(base + (pos << 2));
        if (byteLen < 0 || byteLen > maxStrBytes) return null;
        final int wordLen = (byteLen + 3) >>> 2;
        if (pos + 1 + wordLen > totalWords) return null;
        if (byteLen == 0) return "";
        final int startByte = base + ((pos + 1) << 2);
        final int tail = byteLen & 3;
        if (tail != 0) {
            final int lastWord = le.getInt(startByte + ((wordLen - 1) << 2));
            if ((lastWord & (0xFFFF_FFFF << (tail << 3))) != 0) return null;
        }
        final ByteBuffer slice = le.duplicate();
        slice.position(startByte);
        slice.limit(startByte + byteLen);
        utf8.reset();
        try {
            final CharBuffer chars = utf8.decode(slice);
            return chars.toString();
        } catch (CharacterCodingException e) {
            return null;
        }
    }

    /** Canonical little-endian bytes of {@code options}, or {@code null} when over the limits. */
    public static byte[] encode(List<Option> options, int maxCount, int maxStrBytes) {
        if (options == null || options.size() > maxCount) return null;
        final byte[][] vals = new byte[options.size()][];
        final byte[][] lbls = new byte[options.size()][];
        int totalWords = 1;
        for (int i = 0; i < options.size(); i++) {
            final Option o = options.get(i);
            final byte[] vb = o.value().getBytes(StandardCharsets.UTF_8);
            final byte[] lb = o.label().getBytes(StandardCharsets.UTF_8);
            if (vb.length > maxStrBytes || lb.length > maxStrBytes) return null;
            vals[i] = vb;
            lbls[i] = lb;
            totalWords += 1 + (1 + ((vb.length + 3) >>> 2)) + (1 + ((lb.length + 3) >>> 2));
        }
        final byte[] out = new byte[totalWords << 2];
        final ByteBuffer buf = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(options.size());
        for (int i = 0; i < options.size(); i++) {
            buf.putInt(options.get(i).disabled() ? FLAG_DISABLED : 0);
            putStrWords(buf, vals[i]);
            putStrWords(buf, lbls[i]);
        }
        return out;
    }

    private static void putStrWords(ByteBuffer buf, byte[] utf8) {
        buf.putInt(utf8.length);
        buf.put(utf8);
        for (int p = (4 - (utf8.length & 3)) & 3; p > 0; p--) buf.put((byte) 0);
    }
}
