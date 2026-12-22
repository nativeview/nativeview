package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;

/** Decodes {@code nativeview_store::Length}: f32 bits with a 2-bit primary tag and 6-bit extended sub-tags. */
public final class Length {
    public static final int POINTS = 0;
    public static final int PERCENT = 1;
    public static final int AUTO = 2;
    public static final int CQW = 3;
    public static final int CQH = 4;
    public static final int CQI = 5;
    public static final int CQB = 6;
    public static final int VW = 7;
    public static final int VH = 8;
    public static final int DVH = 9;
    public static final int SVH = 10;
    public static final int LVH = 11;
    public static final int VMIN = 12;
    public static final int VMAX = 13;
    public static final int MIN_CONTENT = 14;
    public static final int MAX_CONTENT = 15;
    public static final int FIT_CONTENT = 16;
    public static final int CALC = 17;

    private Length() {}

    /** Decoded unit constant (primary tag {@code 11} normalizes to {@link #AUTO}). */
    public static int unit(int word) {
        final int tag = word & NvAbi.LENGTH_TAG_MASK;
        if (tag == NvAbi.LENGTH_TAG_POINTS) return POINTS;
        if (tag == NvAbi.LENGTH_TAG_PERCENT) return PERCENT;
        if (tag != NvAbi.LENGTH_TAG_EXT) return AUTO;
        switch (word & NvAbi.LENGTH_EXT_MASK) {
            case NvAbi.LENGTH_EXT_CQW: return CQW;
            case NvAbi.LENGTH_EXT_CQH: return CQH;
            case NvAbi.LENGTH_EXT_CQI: return CQI;
            case NvAbi.LENGTH_EXT_CQB: return CQB;
            case NvAbi.LENGTH_EXT_VW: return VW;
            case NvAbi.LENGTH_EXT_VH: return VH;
            case NvAbi.LENGTH_EXT_DVH: return DVH;
            case NvAbi.LENGTH_EXT_SVH: return SVH;
            case NvAbi.LENGTH_EXT_LVH: return LVH;
            case NvAbi.LENGTH_EXT_VMIN: return VMIN;
            case NvAbi.LENGTH_EXT_VMAX: return VMAX;
            case NvAbi.LENGTH_EXT_MIN_CONTENT: return MIN_CONTENT;
            case NvAbi.LENGTH_EXT_MAX_CONTENT: return MAX_CONTENT;
            case NvAbi.LENGTH_EXT_FIT_CONTENT: return FIT_CONTENT;
            case NvAbi.LENGTH_EXT_CALC: return CALC;
            default: return AUTO;
        }
    }

    /** Magnitude ({@code 0} for {@link #AUTO}, keywords, {@link #CALC}, and invalid tags). */
    public static float value(int word) {
        final int tag = word & NvAbi.LENGTH_TAG_MASK;
        if (tag == NvAbi.LENGTH_TAG_POINTS || tag == NvAbi.LENGTH_TAG_PERCENT) {
            return Float.intBitsToFloat(word & ~NvAbi.LENGTH_TAG_MASK);
        }
        if (tag == NvAbi.LENGTH_TAG_EXT) {
            final int ext = word & NvAbi.LENGTH_EXT_MASK;
            if (ext != NvAbi.LENGTH_EXT_AUTO && ext != NvAbi.LENGTH_EXT_MIN_CONTENT
                    && ext != NvAbi.LENGTH_EXT_MAX_CONTENT && ext != NvAbi.LENGTH_EXT_CALC) {
                return Float.intBitsToFloat(word & ~NvAbi.LENGTH_EXT_MASK);
            }
        }
        return 0f;
    }
}
