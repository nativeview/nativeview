package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables.Values.TextDecoration;
import io.github.nativeview.host.generated.NvTables.Values.TextDecorationStyle;

/**
 * Where a host draws one line of {@code text-decoration} itself, in pixels. One instance is reused
 * for every line, so that drawing allocates nothing.
 */
public final class DecorationStroke {
    /** The proportions Android's {@code Paint} takes for a font without metrics of its own. */
    private static final float UNDERLINE_TOP = 1f / 9f, THICKNESS = 1f / 18f, STRIKE_CENTER = -6f / 21f + THICKNESS / 2f;

    /** Middle of the line, measured down from the baseline. */
    public float center;
    public float thickness;
    /** Distance between the two lines of a {@code double} one. */
    public float pitch;
    /** Width of half a wave, and the distance of its control point from {@link #center}. */
    public float waveHalf, waveAmplitude;

    /**
     * Whether {@code set} ({@code TEXT_DECORATION_SET_*}) carries an override that applies to
     * {@code lines} (an underline offset only applies when {@code UNDERLINE} is set).
     */
    public static boolean hasOwn(int lines, int set) {
        return (set & (NvRuntimeAbi.TEXT_DECORATION_SET_COLOR | NvRuntimeAbi.TEXT_DECORATION_SET_THICKNESS)) != 0
                || ((set & NvRuntimeAbi.TEXT_DECORATION_SET_OFFSET) != 0 && (lines & TextDecoration.UNDERLINE) != 0);
    }

    /**
     * The lines of {@code lines} that the text stack of the system cannot draw: it knows neither
     * overlines nor other styles than {@code solid}, and no color, thickness or offset of a line.
     *
     * @param own whether the run has any applicable color, thickness, or underline offset
     */
    public static int custom(int lines, int style, boolean own) {
        return own || style != TextDecorationStyle.SOLID ? lines : lines & TextDecoration.OVERLINE;
    }

    /**
     * Places {@code line} (one {@code TextDecoration} bit).
     *
     * @param points thickness in logical points, {@code NaN} for the host's own
     * @param offset logical points from the baseline down to the upper edge of an underline, or {@code NaN}
     * @param scale pixels of one logical point, the text scale included
     * @param size font size in pixels
     * @param top upper edge of the line of text, measured down from the baseline (so below zero)
     * @param bottom its lower edge
     */
    public void place(
            int line, int style, float points, float offset, float scale, float size, float top, float bottom) {
        final boolean thick = !Float.isNaN(points), placed = !Float.isNaN(offset);
        final float automatic = Math.max(1f, style == TextDecorationStyle.SOLID && line != TextDecoration.OVERLINE
                ? size * THICKNESS : size / 14f);
        thickness = thick ? Math.max(1f, points * scale) : automatic;
        pitch = thick ? thickness + Math.max(1f, scale) : Math.max(1.5f, thickness * 1.4f);
        waveAmplitude = Math.max(1.5f, thickness * 1.25f);
        waveHalf = Math.max(3f, thickness * 2.5f);
        final float half = thickness * 0.5f + (style == TextDecorationStyle.DOUBLE ? pitch * 0.5f
                : style == TextDecorationStyle.WAVY ? waveAmplitude * 0.5f : 0f);
        if (line == TextDecoration.UNDERLINE) {
            if (placed) center = offset * scale + half;
            else if (thick || style == TextDecorationStyle.SOLID) center = size * UNDERLINE_TOP + half;
            else center = Math.min(bottom - thickness, thickness * 1.6f);
        } else if (line == TextDecoration.OVERLINE) {
            // A thicker overline grows away from the text.
            center = top + (thick ? automatic * 1.3f - half : automatic * 0.8f);
        } else {
            center = size * STRIKE_CENTER;
        }
    }
}
