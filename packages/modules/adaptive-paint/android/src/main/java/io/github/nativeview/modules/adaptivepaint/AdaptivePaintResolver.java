package io.github.nativeview.modules.adaptivepaint;

import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.AdaptivePaint;
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SystemColor;

/**
 * Pure-Java 3-tier adaptive paint resolver and 4-word row codec matching
 * {@code nativeview-adaptive-paint} (Rust), Swift, and Dart:
 * <ol>
 *   <li>Semantic {@link SystemColor} resolved by the OS theme/palette (when non-NONE and resolved)</li>
 *   <li>Explicit dark-mode RGBA pair (when {@code darkMode} is true and present)</li>
 *   <li>Light fallback RGBA (always present)</li>
 * </ol>
 */
public final class AdaptivePaintResolver {
    private AdaptivePaintResolver() {}

    @FunctionalInterface
    public interface SystemColorLookup {
        /** Returns packed RGBA or {@code null} when the role is unhandled by the host palette. */
        Integer resolve(int systemRole, boolean darkMode);
    }

    /** Packs one sparse 4-word {@code nv.adaptive_paint} row using generated {@link AdaptivePaint} specs. */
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
        int w0 = 0;
        w0 |= (bgSystem & 0x1F) << AdaptivePaint.BG_SYSTEM.shift;
        w0 |= (fgSystem & 0x1F) << AdaptivePaint.FG_SYSTEM.shift;
        w0 |= (borderSystem & 0x1F) << AdaptivePaint.BORDER_SYSTEM.shift;
        w0 |= (bgTone & 0x07) << AdaptivePaint.BG_TONE.shift;
        w0 |= (fgTone & 0x07) << AdaptivePaint.FG_TONE.shift;
        if (darkBg != null) {
            w0 |= 1 << AdaptivePaint.DARK_BG.shift;
            words[AdaptivePaint.DARK_BG.valWord] = darkBg;
        }
        if (darkFg != null) {
            w0 |= 1 << AdaptivePaint.DARK_FG.shift;
            words[AdaptivePaint.DARK_FG.valWord] = darkFg;
        }
        if (darkBorder != null) {
            w0 |= 1 << AdaptivePaint.DARK_BORDER.shift;
            words[AdaptivePaint.DARK_BORDER.valWord] = darkBorder;
        }
        words[0] = w0;
        return words;
    }

    public static int resolveChannel(
            int systemRole,
            int lightRgba,
            Integer darkRgba,
            boolean darkMode,
            SystemColorLookup systemLookup) {
        if (systemRole != SystemColor.NONE && systemLookup != null) {
            final Integer resolved = systemLookup.resolve(systemRole, darkMode);
            if (resolved != null) {
                return resolved;
            }
        }
        if (darkMode && darkRgba != null) {
            return darkRgba;
        }
        return lightRgba;
    }

    public static int resolveBackground(
            int[] rowWords, int lightFallbackRgba, boolean darkMode, SystemColorLookup systemLookup) {
        final int w0 = rowWords[0];
        final int role = (w0 >>> AdaptivePaint.BG_SYSTEM.shift) & 0x1F;
        final boolean hasDark = ((w0 >>> AdaptivePaint.DARK_BG.shift) & 1) != 0;
        final Integer dark = hasDark ? rowWords[AdaptivePaint.DARK_BG.valWord] : null;
        return resolveChannel(role, lightFallbackRgba, dark, darkMode, systemLookup);
    }

    public static int resolveForeground(
            int[] rowWords, int lightFallbackRgba, boolean darkMode, SystemColorLookup systemLookup) {
        final int w0 = rowWords[0];
        final int role = (w0 >>> AdaptivePaint.FG_SYSTEM.shift) & 0x1F;
        final boolean hasDark = ((w0 >>> AdaptivePaint.DARK_FG.shift) & 1) != 0;
        final Integer dark = hasDark ? rowWords[AdaptivePaint.DARK_FG.valWord] : null;
        return resolveChannel(role, lightFallbackRgba, dark, darkMode, systemLookup);
    }

    public static int resolveBorder(
            int[] rowWords, int lightFallbackRgba, boolean darkMode, SystemColorLookup systemLookup) {
        final int w0 = rowWords[0];
        final int role = (w0 >>> AdaptivePaint.BORDER_SYSTEM.shift) & 0x1F;
        final boolean hasDark = ((w0 >>> AdaptivePaint.DARK_BORDER.shift) & 1) != 0;
        final Integer dark = hasDark ? rowWords[AdaptivePaint.DARK_BORDER.valWord] : null;
        return resolveChannel(role, lightFallbackRgba, dark, darkMode, systemLookup);
    }
}
