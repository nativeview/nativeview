package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;

/**
 * Reader of the lowered stage chain in {@code nv.res.filter_list} resources
 * ({@code Visual::filter} / {@code Visual::backdrop_filter}), shared by Android Views and Jetpack
 * Compose. The color matrices are computed in Rust ({@code nativeview_tables::filter}); hosts map
 * the three primitive stages ({@link #BLUR}, {@link #MATRIX}, {@link #DROP_SHADOW}) onto their
 * graphics API and never re-derive a matrix.
 */
public final class FilterStages {
    public static final Key64 KIND = NvTables.Visual.FILTER_RESOURCE_KIND;
    /** Stage kind: Gaussian blur, {@code f(0)} = standard deviation in dp. */
    public static final int BLUR = NvRuntimeAbi.FILTER_STAGE_BLUR;
    /** Stage kind: row-major 4x5 color matrix on unpremultiplied sRGB, bias column in 0..1. */
    public static final int MATRIX = NvRuntimeAbi.FILTER_STAGE_MATRIX;
    /** Stage kind: drop shadow, {@code f(0)} dx, {@code f(1)} dy, {@code f(2)} deviation, {@code f(3)} spread, {@link #rgba}. */
    public static final int DROP_SHADOW = NvRuntimeAbi.FILTER_STAGE_DROP_SHADOW;
    /** Stage kind: morphology, {@code f(0)} 0 dilate / 1 erode, {@code f(1)} x radius, {@code f(2)} y radius. */
    public static final int MORPHOLOGY = NvRuntimeAbi.FILTER_STAGE_MORPHOLOGY;
    /** Stage kind: directional blur, {@code f(0)} deviation, {@code f(1)} angle in degrees. */
    public static final int DIRECTIONAL_BLUR = NvRuntimeAbi.FILTER_STAGE_DIRECTIONAL_BLUR;
    /** The empty chain. */
    public static final FilterStages NONE = new FilterStages(new int[0], new float[0], new int[0], NvRuntimeAbi.BLUR_MATERIAL_NONE);

    private static final int STRIDE = NvRuntimeAbi.FILTER_STAGE_WORDS;

    private final int[] kinds;
    private final float[] params; // 20 per stage
    private final int[] colors;
    private final int materialHint;

    private FilterStages(int[] kinds, float[] params, int[] colors, int materialHint) {
        this.kinds = kinds;
        this.params = params;
        this.colors = colors;
        this.materialHint = materialHint;
    }

    /** Decodes a payload; {@code null} when malformed. */
    public static FilterStages decode(ByteBuffer src) {
        final ByteBuffer b = src.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int bytes = b.remaining();
        if ((bytes & 3) != 0 || bytes < NvRuntimeAbi.FILTER_HEADER_WORDS * 4) return null;
        final int base = b.position();
        final int words = bytes / 4;
        final int count = b.getInt(base + 4);
        final int offset = b.getInt(base + 8);
        final int materialHint = b.getInt(base + 12);
        if (count < 0 || count > NvRuntimeAbi.FILTER_MAX_STAGES || offset < NvRuntimeAbi.FILTER_HEADER_WORDS
                || materialHint < 0 || materialHint > NvRuntimeAbi.BLUR_MATERIAL_MAX
                || (long) offset + (long) count * STRIDE != words) {
            return null;
        }
        final int[] kinds = new int[count];
        final float[] params = new float[count * 20];
        final int[] colors = new int[count];
        for (int i = 0; i < count; i++) {
            final int at = base + (offset + i * STRIDE) * 4;
            final int kind = b.getInt(at);
            if (kind < BLUR || kind > DIRECTIONAL_BLUR) return null;
            kinds[i] = kind;
            for (int k = 0; k < 20; k++) {
                final float v = b.getFloat(at + 4 + k * 4);
                if (!Float.isFinite(v)) return null;
                params[i * 20 + k] = v;
            }
            colors[i] = b.getInt(at + 84);
        }
        return (count == 0 && materialHint == NvRuntimeAbi.BLUR_MATERIAL_NONE)
                ? NONE : new FilterStages(kinds, params, colors, materialHint);
    }

    /** Native blur material hint ({@code NvRuntimeAbi.BLUR_MATERIAL_*}). */
    public int materialHint() { return materialHint; }

    public int count() { return kinds.length; }

    public boolean isEmpty() { return kinds.length == 0; }

    public int kind(int stage) { return kinds[stage]; }

    /** Parameter {@code k} (0..20) of {@code stage}. */
    public float f(int stage, int k) { return params[stage * 20 + k]; }

    /** Straight drop-shadow color of {@code stage} ({@code r | g << 8 | b << 16 | a << 24}). */
    public int rgba(int stage) { return colors[stage]; }

    /**
     * The 4x5 matrix of a {@link #MATRIX} stage in Android {@code ColorMatrix} form: same order,
     * bias column scaled to 0..255.
     */
    public float[] androidColorMatrix(int stage) {
        final float[] m = Arrays.copyOfRange(params, stage * 20, stage * 20 + 20);
        for (int row = 0; row < 4; row++) m[row * 5 + 4] *= 255f;
        return m;
    }

    /** Android blur radius of a deviation: the inverse of Skia's {@code sigma = 0.57735 r + 0.5}. */
    public static float androidBlurRadius(float sigma) {
        return sigma <= 0.5f ? 0f : (sigma - 0.5f) / 0.57735f;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof FilterStages)) return false;
        final FilterStages s = (FilterStages) o;
        return materialHint == s.materialHint
                && Arrays.equals(kinds, s.kinds) && Arrays.equals(params, s.params) && Arrays.equals(colors, s.colors);
    }

    @Override
    public int hashCode() {
        return 31 * (31 * (31 * Arrays.hashCode(kinds) + Arrays.hashCode(params)) + Arrays.hashCode(colors)) + materialHint;
    }
}
