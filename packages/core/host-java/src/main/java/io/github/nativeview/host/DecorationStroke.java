package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables.Values.TextDecoration;
import io.github.nativeview.host.generated.NvTables.Values.TextDecorationStyle;

import java.util.Arrays;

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
     * Reusable zero-allocation collector that sorts visual horizontal intervals {@code [x0, x1]}
     * left-to-right and merges touching/overlapping pieces while preserving undecorated BiDi gaps.
     */
    public static final class Intervals {
        private float[] coords = new float[8];
        private int count;

        public void clear() { count = 0; }
        public int size() { return count; }
        public float start(int i) { return coords[i << 1]; }
        public float end(int i) { return coords[(i << 1) | 1]; }

        public void add(float a, float b) {
            final float lo = Math.min(a, b), hi = Math.max(a, b);
            if (!(hi > lo) || !Float.isFinite(lo) || !Float.isFinite(hi)) return;
            final int pos = count << 1;
            if (pos + 2 > coords.length) coords = Arrays.copyOf(coords, coords.length << 1);
            coords[pos] = lo;
            coords[pos + 1] = hi;
            count++;
        }

        public void sortAndMerge(float eps) {
            for (int i = 1; i < count; i++) {
                final float lo = coords[i << 1], hi = coords[(i << 1) | 1];
                int j = i - 1;
                while (j >= 0 && coords[j << 1] > lo) {
                    coords[(j + 1) << 1] = coords[j << 1];
                    coords[((j + 1) << 1) | 1] = coords[(j << 1) | 1];
                    j--;
                }
                coords[(j + 1) << 1] = lo;
                coords[((j + 1) << 1) | 1] = hi;
            }
            if (count <= 1) return;
            int w = 0;
            for (int r = 1; r < count; r++) {
                final float rLo = coords[r << 1], rHi = coords[(r << 1) | 1];
                final int wHiIdx = (w << 1) | 1;
                if (rLo <= coords[wHiIdx] + eps) {
                    if (rHi > coords[wHiIdx]) coords[wHiIdx] = rHi;
                } else {
                    w++;
                    coords[w << 1] = rLo;
                    coords[(w << 1) | 1] = rHi;
                }
            }
            count = w + 1;
        }
    }

    /**
     * The lines of {@code lines} that the text stack of the system cannot draw: it knows neither
     * overlines nor styles other than {@code solid}, and no custom color, thickness, or underline
     * offset. Per-bit: an underline offset claims only {@link TextDecoration#UNDERLINE}, leaving
     * {@link TextDecoration#LINE_THROUGH} on the native path when color/thickness/style are default.
     *
     * @param set {@code TEXT_DECORATION_SET_*} bitmask of explicitly set overrides
     */
    public static int custom(int lines, int style, int set) {
        if (lines == 0) return 0;
        if (style != TextDecorationStyle.SOLID
                || (set & (NvRuntimeAbi.TEXT_DECORATION_SET_COLOR | NvRuntimeAbi.TEXT_DECORATION_SET_THICKNESS)) != 0) {
            return lines;
        }
        int mask = TextDecoration.OVERLINE;
        if ((set & NvRuntimeAbi.TEXT_DECORATION_SET_OFFSET) != 0) mask |= TextDecoration.UNDERLINE;
        return lines & mask;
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
