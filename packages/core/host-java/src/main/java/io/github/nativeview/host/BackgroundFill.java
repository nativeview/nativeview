package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * Shared pure-JVM wire codec and CSS Color 4 converter for {@code nv.res.background_fill}
 * {@code Solid} (tag {@code 0}) and {@code WideSolid} (tag {@code 3}), bit-identical to
 * {@code nativeview_tables::BackgroundFillRes} and {@code nativeview_tables::wide_color}.
 */
public final class BackgroundFill {
    public static final Key64 KIND = NvTables.Visual.BACKGROUND_FILL_RESOURCE_KIND;
    public static final int TAG_SOLID = 0;
    public static final int TAG_LINEAR = 1;
    public static final int TAG_RADIAL = 2;
    public static final int TAG_WIDE_SOLID = 3;

    private static final int NEG_ZERO_BITS = 0x80000000;

    // Exact CSS Color 4 D65 matrices (matching packages/core/tables/src/wide_color/mod.rs).
    private static final double[][] LIN_P3_TO_XYZ = {
        {0.4865709486482162, 0.26566769316909306, 0.1982172852343625},
        {0.2289745640697488, 0.6917385218365064, 0.079286914093745},
        {0.0, 0.04511338185890264, 1.043944368900976},
    };
    private static final double[][] LIN_REC2020_TO_XYZ = {
        {0.6369580483012914, 0.14461690358620832, 0.1688809751641721},
        {0.2627002120112671, 0.6779980715188708, 0.05930171646986196},
        {0.0, 0.028072693049087428, 1.060985057710791},
    };
    private static final double[][] XYZ_TO_LIN_SRGB = {
        {3.2409699419045213, -1.5373831775700935, -0.4986107602930033},
        {-0.9692436362808798, 1.8759675015077206, 0.04155505740717561},
        {0.05563007969699361, -0.20397695888897657, 1.0569715142428786},
    };

    /** Supported wide-gamut / HDR color spaces matching {@code nativeview_tables::ColorSpace}. */
    public enum ColorSpace {
        SRGB(0, "srgb"),
        DISPLAY_P3(1, "display-p3"),
        REC2020(2, "rec2020"),
        LINEAR_SRGB(3, "srgb-linear"),
        LINEAR_DISPLAY_P3(4, "display-p3-linear");

        public final int id;
        public final String cssName;

        ColorSpace(int id, String cssName) {
            this.id = id;
            this.cssName = cssName;
        }

        public static ColorSpace fromId(int raw) {
            switch (raw) {
                case 0: return SRGB;
                case 1: return DISPLAY_P3;
                case 2: return REC2020;
                case 3: return LINEAR_SRGB;
                case 4: return LINEAR_DISPLAY_P3;
                default: return null;
            }
        }
    }

    public final int tag;
    public final int solidRgba;
    public final ColorSpace colorSpace;
    public final float r;
    public final float g;
    public final float b;
    public final float a;

    private BackgroundFill(int tag, int solidRgba, ColorSpace colorSpace, float r, float g, float b, float a) {
        this.tag = tag;
        this.solidRgba = solidRgba;
        this.colorSpace = colorSpace;
        this.r = r;
        this.g = g;
        this.b = b;
        this.a = a;
    }

    /** Constructs a {@code Solid} sRGB RGBA8888 background fill (tag {@code 0}). */
    public static BackgroundFill solid(int rgba) {
        return new BackgroundFill(
                TAG_SOLID, rgba, ColorSpace.SRGB,
                Rgba.r(rgba) / 255f, Rgba.g(rgba) / 255f, Rgba.b(rgba) / 255f, Rgba.a(rgba) / 255f);
    }

    /** Constructs a canonical {@code WideSolid} fill (tag {@code 3}), canonicalizing {@code -0.0} to {@code +0.0}. */
    public static BackgroundFill wideSolid(ColorSpace space, float r, float g, float b, float a) {
        if (space == null || !Float.isFinite(r) || !Float.isFinite(g)
                || !Float.isFinite(b) || !Float.isFinite(a) || a < 0f || a > 1f) {
            throw new IllegalArgumentException("invalid WideSolid color");
        }
        return new BackgroundFill(
                TAG_WIDE_SOLID, 0, space,
                r == 0f ? 0f : r, g == 0f ? 0f : g, b == 0f ? 0f : b, a == 0f ? 0f : a);
    }

    public boolean isSolid() { return tag == TAG_SOLID; }
    public boolean isWideSolid() { return tag == TAG_WIDE_SOLID; }
    public boolean hasVisibleAlpha() { return tag == TAG_SOLID ? Rgba.a(solidRgba) != 0 : a > 0f; }

    /**
     * Strictly decodes {@code Solid} (tag {@code 0}) or {@code WideSolid} (tag {@code 3}) from
     * {@code nv.res.background_fill} little-endian words; returns {@code null} if malformed or
     * another fill variant.
     */
    public static BackgroundFill decode(ByteBuffer raw) {
        if (raw == null) return null;
        final ByteBuffer buf = raw.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int rem = buf.remaining();
        if ((rem & 3) != 0 || rem < 4) return null;
        final int tag = buf.getInt();
        if (tag == TAG_SOLID) {
            return rem == 8 ? solid(buf.getInt()) : null;
        }
        if (tag == TAG_WIDE_SOLID) {
            if (rem != 24) return null;
            final ColorSpace cs = ColorSpace.fromId(buf.getInt());
            if (cs == null) return null;
            final int rb = buf.getInt();
            final int gb = buf.getInt();
            final int bb = buf.getInt();
            final int ab = buf.getInt();
            if (rb == NEG_ZERO_BITS || gb == NEG_ZERO_BITS || bb == NEG_ZERO_BITS || ab == NEG_ZERO_BITS) {
                return null;
            }
            final float rf = Float.intBitsToFloat(rb);
            final float gf = Float.intBitsToFloat(gb);
            final float bf = Float.intBitsToFloat(bb);
            final float af = Float.intBitsToFloat(ab);
            if (!Float.isFinite(rf) || !Float.isFinite(gf) || !Float.isFinite(bf)
                    || !Float.isFinite(af) || af < 0f || af > 1f) {
                return null;
            }
            return new BackgroundFill(TAG_WIDE_SOLID, 0, cs, rf, gf, bf, af);
        }
        return null;
    }

    /** Encodes canonical {@code nv.res.background_fill} little-endian words. */
    public byte[] encode() {
        if (tag == TAG_SOLID) {
            final ByteBuffer buf = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN);
            buf.putInt(TAG_SOLID).putInt(solidRgba);
            return buf.array();
        }
        final ByteBuffer buf = ByteBuffer.allocate(24).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(TAG_WIDE_SOLID)
                .putInt(colorSpace.id)
                .putInt(Float.floatToRawIntBits(r == 0f ? 0f : r))
                .putInt(Float.floatToRawIntBits(g == 0f ? 0f : g))
                .putInt(Float.floatToRawIntBits(b == 0f ? 0f : b))
                .putInt(Float.floatToRawIntBits(a == 0f ? 0f : a));
        return buf.array();
    }

    /** Converts {@code (r, g, b)} into extended linear-sRGB (scRGB) into {@code outRgb3} (zero alloc). */
    public void toLinearSrgb(float[] outRgb3) {
        final double dr = r, dg = g, db = b;
        switch (colorSpace) {
            case SRGB:
                outRgb3[0] = (float) srgbToLinear(dr);
                outRgb3[1] = (float) srgbToLinear(dg);
                outRgb3[2] = (float) srgbToLinear(db);
                return;
            case LINEAR_SRGB:
                outRgb3[0] = r;
                outRgb3[1] = g;
                outRgb3[2] = b;
                return;
            case DISPLAY_P3:
                mulXyzToLinSrgb(LIN_P3_TO_XYZ, srgbToLinear(dr), srgbToLinear(dg), srgbToLinear(db), outRgb3);
                return;
            case LINEAR_DISPLAY_P3:
                mulXyzToLinSrgb(LIN_P3_TO_XYZ, dr, dg, db, outRgb3);
                return;
            case REC2020:
                mulXyzToLinSrgb(LIN_REC2020_TO_XYZ, rec2020ToLinear(dr), rec2020ToLinear(dg), rec2020ToLinear(db), outRgb3);
                return;
        }
    }

    /**
     * Converts to 8-bit sRGB {@code ARGB8888} via CSS Color 4 §13.2 OKLab chroma bisection
     * (matching {@code nativeview_tables::wide_color::WideColor::to_srgb_gamut_mapped}).
     */
    public int toSrgbArgb() {
        if (tag == TAG_SOLID) return Rgba.toArgb(solidRgba);
        final float[] linF = new float[3];
        toLinearSrgb(linF);
        final double r0 = linF[0], g0 = linF[1], b0 = linF[2];
        double mr = r0, mg = g0, mb = b0;
        if (!inUnitGamut(r0, g0, b0)) {
            final double lC = Math.cbrt(0.4122214708 * r0 + 0.5363325363 * g0 + 0.0514459929 * b0);
            final double mC = Math.cbrt(0.2119034982 * r0 + 0.6806995451 * g0 + 0.1073969566 * b0);
            final double sC = Math.cbrt(0.0883024619 * r0 + 0.2817188376 * g0 + 0.6299787005 * b0);
            final double okL = 0.2104542553 * lC + 0.7936177850 * mC - 0.0040720468 * sC;
            final double okA = 1.9779984951 * lC - 2.4285922050 * mC + 0.4505937099 * sC;
            final double okB = 0.0259040371 * lC + 0.7827717662 * mC - 0.8086757660 * sC;
            if (okL <= 0.0) {
                mr = 0.0; mg = 0.0; mb = 0.0;
            } else if (okL >= 1.0) {
                mr = 1.0; mg = 1.0; mb = 1.0;
            } else {
                final double[] cand = new double[3];
                oklabToLinSrgb(okL, 0.0, 0.0, cand);
                mr = cand[0]; mg = cand[1]; mb = cand[2];
                double lo = 0.0, hi = 1.0;
                for (int step = 0; step < 18; step++) {
                    final double mid = 0.5 * (lo + hi);
                    oklabToLinSrgb(okL, okA * mid, okB * mid, cand);
                    if (inUnitGamut(cand[0], cand[1], cand[2])) {
                        lo = mid;
                        mr = cand[0]; mg = cand[1]; mb = cand[2];
                    } else {
                        hi = mid;
                    }
                }
            }
        }
        final int a8 = toU8(a);
        final int r8 = toU8(linearToSrgb(clamp01(mr)));
        final int g8 = toU8(linearToSrgb(clamp01(mg)));
        final int b8 = toU8(linearToSrgb(clamp01(mb)));
        return (a8 << 24) | (r8 << 16) | (g8 << 8) | b8;
    }

    private static boolean inUnitGamut(double r, double g, double b) {
        final double eps = 1e-6;
        return r >= -eps && r <= 1.0 + eps && g >= -eps && g <= 1.0 + eps && b >= -eps && b <= 1.0 + eps;
    }

    private static void oklabToLinSrgb(double okL, double okA, double okB, double[] out) {
        final double l = okL + 0.3963377774 * okA + 0.2158037573 * okB;
        final double m = okL - 0.1055613458 * okA - 0.0638541728 * okB;
        final double s = okL - 0.0894841775 * okA - 1.2914855480 * okB;
        final double l3 = l * l * l;
        final double m3 = m * m * m;
        final double s3 = s * s * s;
        out[0] = 4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3;
        out[1] = -1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3;
        out[2] = -0.0041960863 * l3 - 0.7034186147 * m3 + 1.7076147010 * s3;
    }

    private static void mulXyzToLinSrgb(double[][] toXyz, double lr, double lg, double lb, float[] out) {
        final double x = toXyz[0][0] * lr + toXyz[0][1] * lg + toXyz[0][2] * lb;
        final double y = toXyz[1][0] * lr + toXyz[1][1] * lg + toXyz[1][2] * lb;
        final double z = toXyz[2][0] * lr + toXyz[2][1] * lg + toXyz[2][2] * lb;
        out[0] = (float) (XYZ_TO_LIN_SRGB[0][0] * x + XYZ_TO_LIN_SRGB[0][1] * y + XYZ_TO_LIN_SRGB[0][2] * z);
        out[1] = (float) (XYZ_TO_LIN_SRGB[1][0] * x + XYZ_TO_LIN_SRGB[1][1] * y + XYZ_TO_LIN_SRGB[1][2] * z);
        out[2] = (float) (XYZ_TO_LIN_SRGB[2][0] * x + XYZ_TO_LIN_SRGB[2][1] * y + XYZ_TO_LIN_SRGB[2][2] * z);
    }

    private static double srgbToLinear(double c) {
        final double a = Math.abs(c);
        if (a <= 0.04045) return c / 12.92;
        return Math.copySign(Math.pow((a + 0.055) / 1.055, 2.4), c);
    }

    private static double linearToSrgb(double c) {
        final double a = Math.abs(c);
        if (a <= 0.0031308) return 12.92 * c;
        return Math.copySign(1.055 * Math.pow(a, 1.0 / 2.4) - 0.055, c);
    }

    private static double rec2020ToLinear(double c) {
        final double alpha = 1.09929682680944;
        final double beta = 0.018053968510807;
        final double a = Math.abs(c);
        if (a < 4.5 * beta) return c / 4.5;
        return Math.copySign(Math.pow((a + alpha - 1.0) / alpha, 1.0 / 0.45), c);
    }

    private static double clamp01(double v) {
        return v <= 0.0 ? 0.0 : (v >= 1.0 ? 1.0 : v);
    }

    private static int toU8(double v) {
        return (int) Math.round(clamp01(v) * 255.0);
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof BackgroundFill)) return false;
        final BackgroundFill that = (BackgroundFill) o;
        if (tag != that.tag) return false;
        if (tag == TAG_SOLID) return solidRgba == that.solidRgba;
        return colorSpace == that.colorSpace
                && Float.floatToRawIntBits(r) == Float.floatToRawIntBits(that.r)
                && Float.floatToRawIntBits(g) == Float.floatToRawIntBits(that.g)
                && Float.floatToRawIntBits(b) == Float.floatToRawIntBits(that.b)
                && Float.floatToRawIntBits(a) == Float.floatToRawIntBits(that.a);
    }

    @Override
    public int hashCode() {
        if (tag == TAG_SOLID) return 31 * tag + solidRgba;
        int h = tag;
        h = 31 * h + colorSpace.id;
        h = 31 * h + Float.floatToRawIntBits(r);
        h = 31 * h + Float.floatToRawIntBits(g);
        h = 31 * h + Float.floatToRawIntBits(b);
        return 31 * h + Float.floatToRawIntBits(a);
    }
}
