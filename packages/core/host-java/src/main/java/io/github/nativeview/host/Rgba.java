package io.github.nativeview.host;

/** Channels of a packed {@code RGBA8888} word ({@code r | g<<8 | b<<16 | a<<24}). */
public final class Rgba {
    private Rgba() {}

    /** Packs 8-bit {@code (r, g, b, a)} channels (masked) into {@code RGBA8888}. */
    public static int pack(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    public static int r(int packed) {
        return packed & 0xFF;
    }

    public static int g(int packed) {
        return (packed >>> 8) & 0xFF;
    }

    public static int b(int packed) {
        return (packed >>> 16) & 0xFF;
    }

    public static int a(int packed) {
        return packed >>> 24;
    }

    /** Android / AWT / Compose {@code ARGB8888} ({@code a<<24 | r<<16 | g<<8 | b}). */
    public static int toArgb(int packed) {
        return (packed & 0xFF00FF00) | (packed & 0xFF) << 16 | (packed >>> 16) & 0xFF;
    }

    /** Packed {@code RGBA8888} from Android / AWT / Compose {@code ARGB8888} (R/B swap involution). */
    public static int fromArgb(int argb) {
        return toArgb(argb);
    }

    /**
     * Composites a possibly translucent packed {@code RGBA8888} foreground over an opaque packed
     * {@code RGBA8888} base surface, always returning an opaque ({@code alpha == 255}) color.
     */
    public static int compositeOverOpaque(int fgRgba, int opaqueBgRgba) {
        final int a = a(fgRgba);
        if (a >= 255) return fgRgba;
        if (a <= 0) return opaqueBgRgba | 0xFF000000;
        final int inv = 255 - a;
        final int r = (r(fgRgba) * a + r(opaqueBgRgba) * inv + 127) / 255;
        final int g = (g(fgRgba) * a + g(opaqueBgRgba) * inv + 127) / 255;
        final int b = (b(fgRgba) * a + b(opaqueBgRgba) * inv + 127) / 255;
        return (0xFF << 24) | (b << 16) | (g << 8) | r;
    }

    /** Perceived sRGB luminance in {@code [0, 255]} (fast integer Rec.709 approximation). */
    public static int luma(int packed) {
        return (r(packed) * 54 + g(packed) * 183 + b(packed) * 19) >>> 8;
    }
}
