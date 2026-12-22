package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;

/**
 * Shared pure-JVM wire codec and CSS Color 4 converter for {@code nv.res.background_fill}
 * ({@code Solid}, {@code Linear}, {@code Radial}, and {@code WideSolid}), bit-identical to
 * {@code nativeview_tables::BackgroundFillRes} and {@code nativeview_tables::wide_color}.
 */
public final class BackgroundFill {
    public static final Key64 KIND = NvTables.Visual.BACKGROUND_FILL_RESOURCE_KIND;
    public static final int TAG_SOLID = 0;
    public static final int TAG_LINEAR = 1;
    public static final int TAG_RADIAL = 2;
    public static final int TAG_WIDE_SOLID = 3;
    public static final int TAG_CONIC = 4;

    private static final int MAX_STOPS = 4096;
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
    public final float angleDeg;
    public final float centerX;
    public final float centerY;
    public final float radius;
    public final float startAngleRad;
    private final float[] stopOffsets;
    private final int[] stopRgbas;

    private BackgroundFill(
            int tag, int solidRgba, ColorSpace colorSpace, float r, float g, float b, float a,
            float angleDeg, float centerX, float centerY, float radius, float startAngleRad,
            float[] stopOffsets, int[] stopRgbas) {
        this.tag = tag;
        this.solidRgba = solidRgba;
        this.colorSpace = colorSpace;
        this.r = r;
        this.g = g;
        this.b = b;
        this.a = a;
        this.angleDeg = angleDeg;
        this.centerX = centerX;
        this.centerY = centerY;
        this.radius = radius;
        this.startAngleRad = startAngleRad;
        this.stopOffsets = stopOffsets;
        this.stopRgbas = stopRgbas;
    }

    /** Constructs a {@code Solid} sRGB RGBA8888 background fill (tag {@code 0}). */
    public static BackgroundFill solid(int rgba) {
        return new BackgroundFill(
                TAG_SOLID, rgba, ColorSpace.SRGB,
                Rgba.r(rgba) / 255f, Rgba.g(rgba) / 255f, Rgba.b(rgba) / 255f, Rgba.a(rgba) / 255f,
                180f, 0.5f, 0.5f, 1f, 0f, null, null);
    }

    /** Constructs a canonical {@code WideSolid} fill (tag {@code 3}), canonicalizing {@code -0.0} to {@code +0.0}. */
    public static BackgroundFill wideSolid(ColorSpace space, float r, float g, float b, float a) {
        if (space == null || !Float.isFinite(r) || !Float.isFinite(g)
                || !Float.isFinite(b) || !Float.isFinite(a) || a < 0f || a > 1f) {
            throw new IllegalArgumentException("invalid WideSolid color");
        }
        return new BackgroundFill(
                TAG_WIDE_SOLID, 0, space,
                r == 0f ? 0f : r, g == 0f ? 0f : g, b == 0f ? 0f : b, a == 0f ? 0f : a,
                180f, 0.5f, 0.5f, 1f, 0f, null, null);
    }

    /** Constructs a {@code Linear} gradient fill (tag {@code 1}). */
    public static BackgroundFill linear(float angleDeg, float[] offsets, int[] rgbas) {
        if (!Float.isFinite(angleDeg) || offsets == null || rgbas == null || offsets.length != rgbas.length
                || offsets.length > MAX_STOPS) {
            throw new IllegalArgumentException("invalid linear gradient");
        }
        final float[] off = offsets.clone();
        final int[] col = rgbas.clone();
        normalizeStops(off, col);
        return new BackgroundFill(TAG_LINEAR, 0, ColorSpace.SRGB, 0f, 0f, 0f, 0f, angleDeg, 0.5f, 0.5f, 1f, 0f, off, col);
    }

    /** Constructs a {@code Radial} gradient fill (tag {@code 2}). */
    public static BackgroundFill radial(float centerX, float centerY, float radius, float[] offsets, int[] rgbas) {
        if (!Float.isFinite(centerX) || !Float.isFinite(centerY) || !Float.isFinite(radius) || radius < 0f
                || offsets == null || rgbas == null || offsets.length != rgbas.length || offsets.length > MAX_STOPS) {
            throw new IllegalArgumentException("invalid radial gradient");
        }
        final float[] off = offsets.clone();
        final int[] col = rgbas.clone();
        normalizeStops(off, col);
        return new BackgroundFill(TAG_RADIAL, 0, ColorSpace.SRGB, 0f, 0f, 0f, 0f, 180f, centerX, centerY, radius, 0f, off, col);
    }

    /** Constructs a {@code Conic} gradient fill (tag {@code 4}). */
    public static BackgroundFill conic(float centerX, float centerY, float startAngleRad, float[] offsets, int[] rgbas) {
        if (!Float.isFinite(centerX) || !Float.isFinite(centerY) || !Float.isFinite(startAngleRad)
                || offsets == null || rgbas == null || offsets.length != rgbas.length
                || offsets.length < 2 || offsets.length > MAX_STOPS) {
            throw new IllegalArgumentException("invalid conic gradient");
        }
        final float[] off = offsets.clone();
        final int[] col = rgbas.clone();
        normalizeStops(off, col);
        return new BackgroundFill(TAG_CONIC, 0, ColorSpace.SRGB, 0f, 0f, 0f, 0f, 180f, centerX, centerY, 1f, startAngleRad, off, col);
    }

    public boolean isSolid() { return tag == TAG_SOLID; }
    public boolean isLinear() { return tag == TAG_LINEAR; }
    public boolean isRadial() { return tag == TAG_RADIAL; }
    public boolean isConic() { return tag == TAG_CONIC; }
    public boolean isGradient() { return tag == TAG_LINEAR || tag == TAG_RADIAL || tag == TAG_CONIC; }
    public boolean isWideSolid() { return tag == TAG_WIDE_SOLID; }
    public int stopCount() { return stopOffsets == null ? 0 : stopOffsets.length; }
    public float stopOffset(int index) { return stopOffsets[index]; }
    public int stopRgba(int index) { return stopRgbas[index]; }

    public float[] stopOffsetsCopy() {
        return stopOffsets == null ? new float[0] : stopOffsets.clone();
    }

    public int[] stopArgbsCopy() {
        if (stopRgbas == null) return new int[0];
        final int[] out = new int[stopRgbas.length];
        for (int i = 0; i < stopRgbas.length; i++) out[i] = Rgba.toArgb(stopRgbas[i]);
        return out;
    }

    public boolean hasVisibleAlpha() {
        if (tag == TAG_SOLID) return Rgba.a(solidRgba) != 0;
        if (tag == TAG_WIDE_SOLID) return a > 0f;
        if (stopRgbas == null || stopRgbas.length == 0) return false;
        for (int c : stopRgbas) if (Rgba.a(c) != 0) return true;
        return false;
    }

    /** CSS Images 3/4 linear gradient line endpoints {@code [x0, y0, x1, y1]} for {@code (x, y, w, h)}. */
    public void linearEndpoints(float x, float y, float width, float height, float[] out4) {
        final double rad = (Float.isFinite(angleDeg) ? angleDeg : 180.0) * Math.PI / 180.0;
        final double sinA = Math.sin(rad);
        final double cosA = Math.cos(rad);
        final double ux = sinA;
        final double uy = -cosA;
        final double w = Math.max(0.0, width);
        final double h = Math.max(0.0, height);
        final double half = 0.5 * (Math.abs(w * sinA) + Math.abs(h * cosA));
        final double cx = x + w * 0.5;
        final double cy = y + h * 0.5;
        out4[0] = (float) (cx - ux * half);
        out4[1] = (float) (cy - uy * half);
        out4[2] = (float) (cx + ux * half);
        out4[3] = (float) (cy + uy * half);
    }

    /** Radial gradient geometry {@code [cx, cy, rx, ry]} for {@code (x, y, w, h)}. */
    public void radialGeometry(float x, float y, float width, float height, float[] out4) {
        final float w = Math.max(0f, width);
        final float h = Math.max(0f, height);
        final float r = Float.isFinite(radius) ? Math.max(0f, radius) : 1f;
        out4[0] = x + (Float.isFinite(centerX) ? centerX : 0.5f) * w;
        out4[1] = y + (Float.isFinite(centerY) ? centerY : 0.5f) * h;
        out4[2] = r * w * 0.5f;
        out4[3] = r * h * 0.5f;
    }

    /** Conic gradient geometry {@code [cx, cy, startAngleRad]} for {@code (x, y, w, h)}. */
    public void conicGeometry(float x, float y, float width, float height, float[] out3) {
        final float w = Math.max(0f, width);
        final float h = Math.max(0f, height);
        out3[0] = x + (Float.isFinite(centerX) ? centerX : 0.5f) * w;
        out3[1] = y + (Float.isFinite(centerY) ? centerY : 0.5f) * h;
        out3[2] = Float.isFinite(startAngleRad) ? startAngleRad : 0f;
    }

    private static void normalizeStops(float[] off, int[] col) {
        final int n = off.length;
        boolean sorted = true;
        float prev = 0f;
        for (int i = 0; i < n; i++) {
            final float o = Float.isFinite(off[i]) ? Math.max(0f, Math.min(1f, off[i])) : 0f;
            off[i] = o;
            if (o < prev) sorted = false;
            prev = o;
        }
        if (sorted) return;
        // Stable insertion sort preserves duplicate stop ordering.
        for (int i = 1; i < n; i++) {
            final float ko = off[i];
            final int kc = col[i];
            int j = i - 1;
            while (j >= 0 && off[j] > ko) {
                off[j + 1] = off[j];
                col[j + 1] = col[j];
                j--;
            }
            off[j + 1] = ko;
            col[j + 1] = kc;
        }
    }

    /**
     * Strictly decodes {@code nv.res.background_fill} little-endian words ({@code Solid},
     * {@code Linear}, {@code Radial}, or {@code WideSolid}); returns {@code null} if malformed.
     */
    public static BackgroundFill decode(ByteBuffer raw) {
        if (raw == null) return null;
        final ByteBuffer buf = raw.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int rem = buf.remaining();
        if ((rem & 3) != 0 || rem < 8) return null;
        final int tag = buf.getInt();
        if (tag == TAG_SOLID) {
            return rem == 8 ? solid(buf.getInt()) : null;
        }
        if (tag == TAG_LINEAR) {
            if (rem < 12) return null;
            final float angle = buf.getFloat();
            final int count = buf.getInt();
            if (!Float.isFinite(angle) || count < 0 || count > MAX_STOPS || rem != (3 + count * 2) * 4) return null;
            final float[] off = new float[count];
            final int[] col = new int[count];
            for (int i = 0; i < count; i++) {
                final float o = buf.getFloat();
                if (!Float.isFinite(o)) return null;
                off[i] = o;
                col[i] = buf.getInt();
            }
            normalizeStops(off, col);
            return new BackgroundFill(TAG_LINEAR, 0, ColorSpace.SRGB, 0f, 0f, 0f, 0f, angle, 0.5f, 0.5f, 1f, 0f, off, col);
        }
        if (tag == TAG_RADIAL) {
            if (rem < 20) return null;
            final float cx = buf.getFloat();
            final float cy = buf.getFloat();
            final float rad = buf.getFloat();
            final int count = buf.getInt();
            if (!Float.isFinite(cx) || !Float.isFinite(cy) || !Float.isFinite(rad) || rad < 0f
                    || count < 0 || count > MAX_STOPS || rem != (5 + count * 2) * 4) return null;
            final float[] off = new float[count];
            final int[] col = new int[count];
            for (int i = 0; i < count; i++) {
                final float o = buf.getFloat();
                if (!Float.isFinite(o)) return null;
                off[i] = o;
                col[i] = buf.getInt();
            }
            normalizeStops(off, col);
            return new BackgroundFill(TAG_RADIAL, 0, ColorSpace.SRGB, 0f, 0f, 0f, 0f, 180f, cx, cy, rad, 0f, off, col);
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
            return new BackgroundFill(TAG_WIDE_SOLID, 0, cs, rf, gf, bf, af, 180f, 0.5f, 0.5f, 1f, 0f, null, null);
        }
        if (tag == TAG_CONIC) {
            if (rem < 20) return null;
            final float cx = buf.getFloat();
            final float cy = buf.getFloat();
            final float startRad = buf.getFloat();
            final int count = buf.getInt();
            if (!Float.isFinite(cx) || !Float.isFinite(cy) || !Float.isFinite(startRad)
                    || count < 2 || count > MAX_STOPS || rem != (5 + count * 2) * 4) return null;
            final int stopsStart = buf.position();
            float prev = 0f;
            for (int i = 0; i < count; i++) {
                final float o = buf.getFloat(stopsStart + i * 8);
                if (!Float.isFinite(o) || o < 0f || o > 1f || o < prev) return null;
                prev = o;
            }
            final float[] off = new float[count];
            final int[] col = new int[count];
            for (int i = 0; i < count; i++) {
                off[i] = buf.getFloat();
                col[i] = buf.getInt();
            }
            return new BackgroundFill(TAG_CONIC, 0, ColorSpace.SRGB, 0f, 0f, 0f, 0f, 180f, cx, cy, 1f, startRad, off, col);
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
        if (tag == TAG_LINEAR) {
            final int n = stopCount();
            final ByteBuffer buf = ByteBuffer.allocate((3 + n * 2) * 4).order(ByteOrder.LITTLE_ENDIAN);
            buf.putInt(TAG_LINEAR).putFloat(angleDeg).putInt(n);
            for (int i = 0; i < n; i++) buf.putFloat(stopOffsets[i]).putInt(stopRgbas[i]);
            return buf.array();
        }
        if (tag == TAG_RADIAL) {
            final int n = stopCount();
            final ByteBuffer buf = ByteBuffer.allocate((5 + n * 2) * 4).order(ByteOrder.LITTLE_ENDIAN);
            buf.putInt(TAG_RADIAL).putFloat(centerX).putFloat(centerY).putFloat(radius).putInt(n);
            for (int i = 0; i < n; i++) buf.putFloat(stopOffsets[i]).putInt(stopRgbas[i]);
            return buf.array();
        }
        if (tag == TAG_CONIC) {
            final int n = stopCount();
            final ByteBuffer buf = ByteBuffer.allocate((5 + n * 2) * 4).order(ByteOrder.LITTLE_ENDIAN);
            buf.putInt(TAG_CONIC).putFloat(centerX).putFloat(centerY).putFloat(startAngleRad).putInt(n);
            for (int i = 0; i < n; i++) buf.putFloat(stopOffsets[i]).putInt(stopRgbas[i]);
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
        if (tag == TAG_LINEAR) {
            return Float.floatToRawIntBits(angleDeg) == Float.floatToRawIntBits(that.angleDeg)
                    && Arrays.equals(stopOffsets, that.stopOffsets)
                    && Arrays.equals(stopRgbas, that.stopRgbas);
        }
        if (tag == TAG_RADIAL) {
            return Float.floatToRawIntBits(centerX) == Float.floatToRawIntBits(that.centerX)
                    && Float.floatToRawIntBits(centerY) == Float.floatToRawIntBits(that.centerY)
                    && Float.floatToRawIntBits(radius) == Float.floatToRawIntBits(that.radius)
                    && Arrays.equals(stopOffsets, that.stopOffsets)
                    && Arrays.equals(stopRgbas, that.stopRgbas);
        }
        if (tag == TAG_CONIC) {
            return Float.floatToRawIntBits(centerX) == Float.floatToRawIntBits(that.centerX)
                    && Float.floatToRawIntBits(centerY) == Float.floatToRawIntBits(that.centerY)
                    && Float.floatToRawIntBits(startAngleRad) == Float.floatToRawIntBits(that.startAngleRad)
                    && Arrays.equals(stopOffsets, that.stopOffsets)
                    && Arrays.equals(stopRgbas, that.stopRgbas);
        }
        return colorSpace == that.colorSpace
                && Float.floatToRawIntBits(r) == Float.floatToRawIntBits(that.r)
                && Float.floatToRawIntBits(g) == Float.floatToRawIntBits(that.g)
                && Float.floatToRawIntBits(b) == Float.floatToRawIntBits(that.b)
                && Float.floatToRawIntBits(a) == Float.floatToRawIntBits(that.a);
    }

    @Override
    public int hashCode() {
        if (tag == TAG_SOLID) return 31 * tag + solidRgba;
        if (tag == TAG_LINEAR) {
            int h = 31 * tag + Float.floatToRawIntBits(angleDeg);
            h = 31 * h + Arrays.hashCode(stopOffsets);
            return 31 * h + Arrays.hashCode(stopRgbas);
        }
        if (tag == TAG_RADIAL) {
            int h = 31 * tag + Float.floatToRawIntBits(centerX);
            h = 31 * h + Float.floatToRawIntBits(centerY);
            h = 31 * h + Float.floatToRawIntBits(radius);
            h = 31 * h + Arrays.hashCode(stopOffsets);
            return 31 * h + Arrays.hashCode(stopRgbas);
        }
        if (tag == TAG_CONIC) {
            int h = 31 * tag + Float.floatToRawIntBits(centerX);
            h = 31 * h + Float.floatToRawIntBits(centerY);
            h = 31 * h + Float.floatToRawIntBits(startAngleRad);
            h = 31 * h + Arrays.hashCode(stopOffsets);
            return 31 * h + Arrays.hashCode(stopRgbas);
        }
        int h = tag;
        h = 31 * h + colorSpace.id;
        h = 31 * h + Float.floatToRawIntBits(r);
        h = 31 * h + Float.floatToRawIntBits(g);
        h = 31 * h + Float.floatToRawIntBits(b);
        return 31 * h + Float.floatToRawIntBits(a);
    }
}
