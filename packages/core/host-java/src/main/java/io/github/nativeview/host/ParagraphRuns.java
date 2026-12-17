package io.github.nativeview.host;

import java.util.Arrays;

/**
 * One compiled attributed paragraph handed to {@link NativeRuntime.TextMeasurer}: UTF-16 text plus
 * per-run parallel arrays. Run {@code i} covers UTF-16 indices {@code [starts[i], ends[i])}.
 * Font settings are CSS / Android setting strings ({@code null} = normal); baseline shifts are the
 * core-resolved superscript / subscript offsets in logical points (positive raises).
 *
 * <p>{@link #equals} / {@link #hashCode} compare everything that shapes the layout (not colors,
 * node ids or flags), so a paragraph is a measurement cache key.
 */
public final class ParagraphRuns {
    public final String text;
    public final int[] starts, ends, nodeIds, flags;
    public final float[] fontSizes;
    public final int[] fontWeights, fontStyles;
    public final String[] fontFamilies, fontVariations, fontFeatures;
    public final float[] letterSpacings, lineHeights;
    public final int[] lineHeightUnits;
    public final float[] baselineShifts;
    public final int textAlign, baseDirection, maxLines, whiteSpace, wordBreak, overflowWrap;
    private final int hash;

    public ParagraphRuns(
            String text, int[] starts, int[] ends, int[] nodeIds, int[] flags, float[] fontSizes,
            int[] fontWeights, int[] fontStyles, String[] fontFamilies, String[] fontVariations,
            String[] fontFeatures, float[] letterSpacings, float[] lineHeights, int[] lineHeightUnits,
            float[] baselineShifts, int textAlign, int baseDirection, int maxLines, int whiteSpace,
            int wordBreak, int overflowWrap) {
        this.text = text;
        this.starts = starts;
        this.ends = ends;
        this.nodeIds = nodeIds;
        this.flags = flags;
        this.fontSizes = fontSizes;
        this.fontWeights = fontWeights;
        this.fontStyles = fontStyles;
        this.fontFamilies = fontFamilies;
        this.fontVariations = fontVariations;
        this.fontFeatures = fontFeatures;
        this.letterSpacings = letterSpacings;
        this.lineHeights = lineHeights;
        this.lineHeightUnits = lineHeightUnits;
        this.baselineShifts = baselineShifts;
        this.textAlign = textAlign;
        this.baseDirection = baseDirection;
        this.maxLines = maxLines;
        this.whiteSpace = whiteSpace;
        this.wordBreak = wordBreak;
        this.overflowWrap = overflowWrap;
        int h = text.hashCode();
        h = 31 * h + Arrays.hashCode(starts);
        h = 31 * h + Arrays.hashCode(ends);
        h = 31 * h + Arrays.hashCode(fontSizes);
        h = 31 * h + Arrays.hashCode(fontWeights);
        h = 31 * h + Arrays.hashCode(fontStyles);
        h = 31 * h + Arrays.hashCode(fontFamilies);
        h = 31 * h + Arrays.hashCode(fontVariations);
        h = 31 * h + Arrays.hashCode(fontFeatures);
        h = 31 * h + Arrays.hashCode(letterSpacings);
        h = 31 * h + Arrays.hashCode(lineHeights);
        h = 31 * h + Arrays.hashCode(lineHeightUnits);
        h = 31 * h + Arrays.hashCode(baselineShifts);
        h = 31 * h + ((((textAlign * 31 + baseDirection) * 31 + maxLines) * 31 + whiteSpace) * 31 + wordBreak) * 31
                + overflowWrap;
        this.hash = h;
    }

    /** A single-run paragraph of {@code text} at {@code fontSize} / {@code fontWeight} with default style. */
    public static ParagraphRuns single(String text, float fontSize, int fontWeight) {
        return new ParagraphRuns(text, new int[] {0}, new int[] {text.length()}, new int[] {0}, new int[] {0},
                new float[] {fontSize}, new int[] {fontWeight}, new int[] {0}, new String[] {""},
                new String[] {null}, new String[] {null}, new float[] {0f}, new float[] {0f}, new int[] {0},
                new float[] {0f}, 0, 0, 0, 0, 0, 0);
    }

    /** Number of runs. */
    public int size() {
        return starts.length;
    }

    /** Run {@code i}'s font family ({@code ""} = the default UI font). */
    public String family(int i) {
        return i < fontFamilies.length && fontFamilies[i] != null ? fontFamilies[i] : "";
    }

    /** Run {@code i}'s variation settings ({@code null} = normal). */
    public String variations(int i) {
        return i < fontVariations.length && fontVariations[i] != null && !fontVariations[i].isEmpty()
                ? fontVariations[i] : null;
    }

    /** Run {@code i}'s feature settings ({@code null} = normal). */
    public String features(int i) {
        return i < fontFeatures.length && fontFeatures[i] != null && !fontFeatures[i].isEmpty()
                ? fontFeatures[i] : null;
    }

    /** Run {@code i}'s baseline shift in logical points ({@code 0} when absent or non-finite). */
    public float baselineShift(int i) {
        return i < baselineShifts.length && Float.isFinite(baselineShifts[i]) ? baselineShifts[i] : 0f;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof ParagraphRuns)) return false;
        final ParagraphRuns p = (ParagraphRuns) o;
        return hash == p.hash && text.equals(p.text) && Arrays.equals(starts, p.starts) && Arrays.equals(ends, p.ends)
                && Arrays.equals(fontSizes, p.fontSizes) && Arrays.equals(fontWeights, p.fontWeights)
                && Arrays.equals(fontStyles, p.fontStyles) && Arrays.equals(fontFamilies, p.fontFamilies)
                && Arrays.equals(fontVariations, p.fontVariations) && Arrays.equals(fontFeatures, p.fontFeatures)
                && Arrays.equals(letterSpacings, p.letterSpacings) && Arrays.equals(lineHeights, p.lineHeights)
                && Arrays.equals(lineHeightUnits, p.lineHeightUnits) && Arrays.equals(baselineShifts, p.baselineShifts)
                && textAlign == p.textAlign && baseDirection == p.baseDirection && maxLines == p.maxLines
                && whiteSpace == p.whiteSpace && wordBreak == p.wordBreak && overflowWrap == p.overflowWrap;
    }

    @Override
    public int hashCode() {
        return hash;
    }
}
