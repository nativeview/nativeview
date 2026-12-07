package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;

/** Decodes {@code nativeview_store::Length}: f32 bits with a 2-bit primary tag and 5-bit extended sub-tags. */
public final class Length {
    public static final int POINTS = 0;
    public static final int PERCENT = 1;
    public static final int AUTO = 2;
    public static final int CQW = 3;
    public static final int CQH = 4;
    public static final int CQI = 5;
    public static final int CQB = 6;

    private Length() {}

    /** Decoded unit constant (primary tag {@code 11} and unknown sub-tags under {@code 10} normalize to {@link #AUTO}). */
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
            default: return AUTO;
        }
    }

    /** Magnitude ({@code 0} for {@link #AUTO} and invalid tags/sub-tags). */
    public static float value(int word) {
        final int tag = word & NvAbi.LENGTH_TAG_MASK;
        if (tag == NvAbi.LENGTH_TAG_POINTS || tag == NvAbi.LENGTH_TAG_PERCENT) {
            return Float.intBitsToFloat(word & ~NvAbi.LENGTH_TAG_MASK);
        }
        if (tag == NvAbi.LENGTH_TAG_EXT) {
            final int ext = word & NvAbi.LENGTH_EXT_MASK;
            if (ext == NvAbi.LENGTH_EXT_CQW || ext == NvAbi.LENGTH_EXT_CQH
                    || ext == NvAbi.LENGTH_EXT_CQI || ext == NvAbi.LENGTH_EXT_CQB) {
                return Float.intBitsToFloat(word & ~NvAbi.LENGTH_EXT_MASK);
            }
        }
        return 0f;
    }
}
