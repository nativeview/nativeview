package io.github.nativeview.modules.adaptivepaint;

import io.github.nativeview.host.FieldSpec;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.AdaptivePaint;
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SystemColor;
import java.util.Objects;

/**
 * Pure-Java 3-tier adaptive paint resolver and 4-word row codec matching
 * {@code nativeview-adaptive-paint} (Rust), Swift, and Dart:
 * <ol>
 *   <li>Semantic {@link SystemColor} resolved by the OS theme/palette (when non-NONE and resolved)</li>
 *   <li>Explicit dark-mode RGBA pair (when {@code darkMode} is true and present)</li>
 *   <li>Light fallback RGBA (always present)</li>
 * </ol>
 *
 * <p>All packed color integers use NativeView's {@code RGBA8888} byte order
 * ({@code r | g << 8 | b << 16 | a << 24}, matching {@link io.github.nativeview.host.Rgba}).
 * Convert to Android {@code ARGB8888} via {@link io.github.nativeview.host.Rgba#toArgb(int)} when
 * passing colors to Android {@code Paint}/{@code Color} APIs.
 */
public final class AdaptivePaintResolver {
    private AdaptivePaintResolver() {}

    @FunctionalInterface
    public interface SystemColorLookup {
        /**
         * Returns packed {@code RGBA8888} ({@code r | g << 8 | b << 16 | a << 24}) or {@code null}
         * when the role is unhandled by the host palette.
         */
        Integer resolve(int systemRole, boolean darkMode);
    }

    private static int fieldMask(FieldSpec spec) {
        return spec.bits >= 32 ? -1 : ((1 << spec.bits) - 1);
    }

    private static void validateRowWords(int[] rowWords) {
        Objects.requireNonNull(rowWords, "rowWords");
        if (rowWords.length < AdaptivePaint.WORDS) {
            throw new IllegalArgumentException(
                    "rowWords length " + rowWords.length + " < " + AdaptivePaint.WORDS);
        }
    }

    private static void validateReader(TableReader reader) {
        Objects.requireNonNull(reader, "reader");
        if (!AdaptivePaint.KEY.equals(reader.key())) {
            throw new IllegalArgumentException("TableReader key mismatch: expected nv.adaptive_paint");
        }
        if (reader.words() < AdaptivePaint.WORDS) {
            throw new IllegalArgumentException(
                    "TableReader words " + reader.words() + " < " + AdaptivePaint.WORDS);
        }
    }

    private static int readBits(int[] rowWords, FieldSpec spec) {
        return (rowWords[spec.word] >>> spec.shift) & fieldMask(spec);
    }

    private static boolean hasWideOptional(int[] rowWords, FieldSpec spec) {
        return readBits(rowWords, spec) != 0;
    }

    private static void writeBits(int[] words, FieldSpec spec, int value) {
        final int mask = fieldMask(spec);
        words[spec.word] =
                (words[spec.word] & ~(mask << spec.shift)) | ((value & mask) << spec.shift);
    }

    private static void writeWideOptional(int[] words, FieldSpec spec, Integer value) {
        final int mask = fieldMask(spec);
        if (value != null) {
            words[spec.word] =
                    (words[spec.word] & ~(mask << spec.shift)) | ((1 & mask) << spec.shift);
            words[spec.valWord] = value.intValue();
        } else {
            words[spec.word] &= ~(mask << spec.shift);
            words[spec.valWord] = 0;
        }
    }

    /**
     * Packs one sparse 4-word {@code nv.adaptive_paint} row using generated {@link AdaptivePaint}
     * {@link FieldSpec} descriptors. Optional dark colors use packed {@code RGBA8888}
     * ({@code r | g << 8 | b << 16 | a << 24}).
     */
    public static int[] packRow(
            int bgSystem,
            int fgSystem,
            int borderSystem,
            int bgTone,
            int fgTone,
            Integer darkBg,
            Integer darkFg,
            Integer darkBorder) {
        final int[] words = AdaptivePaint.defaults();
        writeBits(words, AdaptivePaint.BG_SYSTEM, bgSystem);
        writeBits(words, AdaptivePaint.FG_SYSTEM, fgSystem);
        writeBits(words, AdaptivePaint.BORDER_SYSTEM, borderSystem);
        writeBits(words, AdaptivePaint.BG_TONE, bgTone);
        writeBits(words, AdaptivePaint.FG_TONE, fgTone);
        writeWideOptional(words, AdaptivePaint.DARK_BG, darkBg);
        writeWideOptional(words, AdaptivePaint.DARK_FG, darkFg);
        writeWideOptional(words, AdaptivePaint.DARK_BORDER, darkBorder);
        return words;
    }

    /** Reads {@link AdaptivePaint#BG_TONE} from a packed row array. */
    public static int bgTone(int[] rowWords) {
        validateRowWords(rowWords);
        return readBits(rowWords, AdaptivePaint.BG_TONE);
    }

    /** Reads {@link AdaptivePaint#FG_TONE} from a packed row array. */
    public static int fgTone(int[] rowWords) {
        validateRowWords(rowWords);
        return readBits(rowWords, AdaptivePaint.FG_TONE);
    }

    /** Reads {@link AdaptivePaint#BG_TONE} directly from a {@link TableReader} without copying. */
    public static int bgTone(TableReader reader, int row) {
        validateReader(reader);
        return reader.u32(row, AdaptivePaint.BG_TONE);
    }

    /** Reads {@link AdaptivePaint#FG_TONE} directly from a {@link TableReader} without copying. */
    public static int fgTone(TableReader reader, int row) {
        validateReader(reader);
        return reader.u32(row, AdaptivePaint.FG_TONE);
    }

    /**
     * Resolves one paint channel through the 3-tier precedence chain without boxing {@code darkRgba}.
     * All color values use packed {@code RGBA8888} ({@code r | g << 8 | b << 16 | a << 24}).
     */
    public static int resolveChannel(
            int systemRole,
            int lightRgba,
            boolean hasDark,
            int darkRgba,
            boolean darkMode,
            SystemColorLookup systemLookup) {
        if (systemRole != SystemColor.NONE && systemLookup != null) {
            final Integer resolved = systemLookup.resolve(systemRole, darkMode);
            if (resolved != null) {
                return resolved.intValue();
            }
        }
        if (darkMode && hasDark) {
            return darkRgba;
        }
        return lightRgba;
    }

    /**
     * Convenience overload accepting a nullable boxed {@code darkRgba} in packed {@code RGBA8888}
     * ({@code r | g << 8 | b << 16 | a << 24}).
     */
    public static int resolveChannel(
            int systemRole,
            int lightRgba,
            Integer darkRgba,
            boolean darkMode,
            SystemColorLookup systemLookup) {
        return resolveChannel(
                systemRole,
                lightRgba,
                darkRgba != null,
                darkRgba != null ? darkRgba.intValue() : 0,
                darkMode,
                systemLookup);
    }

    private static int resolveFromArray(
            int[] rowWords,
            FieldSpec systemSpec,
            FieldSpec darkSpec,
            int lightFallbackRgba,
            boolean darkMode,
            SystemColorLookup systemLookup) {
        validateRowWords(rowWords);
        final int role = readBits(rowWords, systemSpec);
        final boolean hasDark = hasWideOptional(rowWords, darkSpec);
        final int darkRgba = hasDark ? rowWords[darkSpec.valWord] : 0;
        return resolveChannel(role, lightFallbackRgba, hasDark, darkRgba, darkMode, systemLookup);
    }

    private static int resolveFromTable(
            TableReader reader,
            int row,
            FieldSpec systemSpec,
            FieldSpec darkSpec,
            int lightFallbackRgba,
            boolean darkMode,
            SystemColorLookup systemLookup) {
        validateReader(reader);
        final int role = reader.u32(row, systemSpec);
        if (role != SystemColor.NONE && systemLookup != null) {
            final Integer resolved = systemLookup.resolve(role, darkMode);
            if (resolved != null) {
                return resolved.intValue();
            }
        }
        if (darkMode && reader.isPresent(row, darkSpec)) {
            return reader.color(row, darkSpec);
        }
        return lightFallbackRgba;
    }

    /** Resolves background paint from a packed row array; returns packed {@code RGBA8888}. */
    public static int resolveBackground(
            int[] rowWords, int lightFallbackRgba, boolean darkMode, SystemColorLookup systemLookup) {
        return resolveFromArray(
                rowWords,
                AdaptivePaint.BG_SYSTEM,
                AdaptivePaint.DARK_BG,
                lightFallbackRgba,
                darkMode,
                systemLookup);
    }

    /** Resolves foreground paint from a packed row array; returns packed {@code RGBA8888}. */
    public static int resolveForeground(
            int[] rowWords, int lightFallbackRgba, boolean darkMode, SystemColorLookup systemLookup) {
        return resolveFromArray(
                rowWords,
                AdaptivePaint.FG_SYSTEM,
                AdaptivePaint.DARK_FG,
                lightFallbackRgba,
                darkMode,
                systemLookup);
    }

    /** Resolves border paint from a packed row array; returns packed {@code RGBA8888}. */
    public static int resolveBorder(
            int[] rowWords, int lightFallbackRgba, boolean darkMode, SystemColorLookup systemLookup) {
        return resolveFromArray(
                rowWords,
                AdaptivePaint.BORDER_SYSTEM,
                AdaptivePaint.DARK_BORDER,
                lightFallbackRgba,
                darkMode,
                systemLookup);
    }

    /**
     * Resolves background paint directly from a {@link TableReader} row without copying a row
     * array; returns packed {@code RGBA8888}.
     */
    public static int resolveBackground(
            TableReader reader,
            int row,
            int lightFallbackRgba,
            boolean darkMode,
            SystemColorLookup systemLookup) {
        return resolveFromTable(
                reader,
                row,
                AdaptivePaint.BG_SYSTEM,
                AdaptivePaint.DARK_BG,
                lightFallbackRgba,
                darkMode,
                systemLookup);
    }

    /**
     * Resolves foreground paint directly from a {@link TableReader} row without copying a row
     * array; returns packed {@code RGBA8888}.
     */
    public static int resolveForeground(
            TableReader reader,
            int row,
            int lightFallbackRgba,
            boolean darkMode,
            SystemColorLookup systemLookup) {
        return resolveFromTable(
                reader,
                row,
                AdaptivePaint.FG_SYSTEM,
                AdaptivePaint.DARK_FG,
                lightFallbackRgba,
                darkMode,
                systemLookup);
    }

    /**
     * Resolves border paint directly from a {@link TableReader} row without copying a row array;
     * returns packed {@code RGBA8888}.
     */
    public static int resolveBorder(
            TableReader reader,
            int row,
            int lightFallbackRgba,
            boolean darkMode,
            SystemColorLookup systemLookup) {
        return resolveFromTable(
                reader,
                row,
                AdaptivePaint.BORDER_SYSTEM,
                AdaptivePaint.DARK_BORDER,
                lightFallbackRgba,
                darkMode,
                systemLookup);
    }
}
