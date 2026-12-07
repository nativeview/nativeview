package io.github.nativeview.modules.canvas;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import java.io.File;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * Single-source canonical 96x96 cross-host canvas parity fixture (12 ops, 68 words / 272 bytes)
 * and pixel verifier shared across Android Views ({@code nativeview-canvas-android}) and Jetpack
 * Compose ({@code nativeview-canvas-compose}) Robolectric NATIVE tests.
 */
public final class CanonicalParity96x96 {
    public static final int WIDTH = 96;
    public static final int HEIGHT = 96;
    public static final int OP_COUNT = 12;
    public static final int WORD_LEN = 68;
    public static final int BYTE_LEN = WORD_LEN * 4;

    @FunctionalInterface
    public interface PixelSampler {
        /** Returns packed Android ARGB8888 ({@code a<<24 | r<<16 | g<<8 | b}) at {@code (x, y)}. */
        int argb(int x, int y);
    }

    private CanonicalParity96x96() {}

    public static int packRgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    public static ByteBuffer buildDrawList() {
        final ByteBuffer b = ByteBuffer.allocate(BYTE_LEN).order(ByteOrder.LITTLE_ENDIAN);
        b.putInt(OP_COUNT);
        // 1. clear(10, 20, 30)
        b.putInt(DrawList.OP_CLEAR).putInt(packRgba(10, 20, 30, 255));
        // 2. fill_rect(4, 4, 24, 24, rgb(220, 38, 38))
        b.putInt(DrawList.OP_FILL_RECT).putFloat(4f).putFloat(4f).putFloat(24f).putFloat(24f)
                .putInt(packRgba(220, 38, 38, 255));
        // 3. fill_rounded_rect(34, 4, 24, 24, 6, rgb(16, 185, 129))
        b.putInt(DrawList.OP_FILL_ROUNDED_RECT).putFloat(34f).putFloat(4f).putFloat(24f).putFloat(24f)
                .putFloat(6f).putInt(packRgba(16, 185, 129, 255));
        // 4. fill_circle(76, 16, 10, rgb(37, 99, 235))
        b.putInt(DrawList.OP_FILL_CIRCLE).putFloat(76f).putFloat(16f).putFloat(10f)
                .putInt(packRgba(37, 99, 235, 255));
        // 5. fill_rect(4, 30, 24, 8, rgba(255, 255, 255, 128))
        b.putInt(DrawList.OP_FILL_RECT).putFloat(4f).putFloat(30f).putFloat(24f).putFloat(8f)
                .putInt(packRgba(255, 255, 255, 128));
        // 6. stroke_line(4, 42, 92, 42, 4, rgb(245, 158, 11))
        b.putInt(DrawList.OP_STROKE_LINE).putFloat(4f).putFloat(42f).putFloat(92f).putFloat(42f)
                .putFloat(4f).putInt(packRgba(245, 158, 11, 255));
        // 7. stroke_polyline([(6, 62), (48, 52), (90, 62)], 4, rgb(236, 72, 153))
        b.putInt(DrawList.OP_STROKE_POLYLINE).putFloat(4f).putInt(packRgba(236, 72, 153, 255)).putInt(3)
                .putFloat(6f).putFloat(62f).putFloat(48f).putFloat(52f).putFloat(90f).putFloat(62f);
        // 8. stroke_polyline([(84, 80)], 6, rgb(251, 146, 60))
        b.putInt(DrawList.OP_STROKE_POLYLINE).putFloat(6f).putInt(packRgba(251, 146, 60, 255)).putInt(1)
                .putFloat(84f).putFloat(80f);
        // 9. clip_rect(10, 70, 30, 20)
        b.putInt(DrawList.OP_CLIP_RECT).putFloat(10f).putFloat(70f).putFloat(30f).putFloat(20f);
        // 10. fill_rect(0, 70, 70, 20, rgb(255, 255, 255))
        b.putInt(DrawList.OP_FILL_RECT).putFloat(0f).putFloat(70f).putFloat(70f).putFloat(20f)
                .putInt(packRgba(255, 255, 255, 255));
        // 11. restore_clip()
        b.putInt(DrawList.OP_RESTORE_CLIP);
        // 12. fill_rect(52, 74, 16, 12, rgb(56, 189, 248))
        b.putInt(DrawList.OP_FILL_RECT).putFloat(52f).putFloat(74f).putFloat(16f).putFloat(12f)
                .putInt(packRgba(56, 189, 248, 255));
        if (b.position() != BYTE_LEN) {
            throw new IllegalStateException("expected " + BYTE_LEN + " bytes, wrote " + b.position());
        }
        b.flip();
        return b;
    }

    public static byte[] buildDrawListBytes() {
        return buildDrawList().array();
    }

    private static void checkRgb(PixelSampler s, String name, int x, int y, int er, int eg, int eb, int tol) {
        final int argb = s.argb(x, y);
        final int a = (argb >>> 24) & 0xFF;
        final int r = (argb >>> 16) & 0xFF;
        final int g = (argb >>> 8) & 0xFF;
        final int b = argb & 0xFF;
        if (a != 255 || Math.abs(r - er) > tol || Math.abs(g - eg) > tol || Math.abs(b - eb) > tol) {
            throw new AssertionError(
                    "probe '" + name + "' at (" + x + "," + y + "): expected (" + er + "," + eg + "," + eb
                            + ",255) +/-" + tol + ", got (" + r + "," + g + "," + b + "," + a + ")");
        }
    }

    /** Verifies all 12 canonical probes AND compares all 9,216 pixels against Skia's golden PNG. */
    public static void verifyParity(PixelSampler sampler) {
        checkRgb(sampler, "clear", 2, 2, 10, 20, 30, 2);
        checkRgb(sampler, "fill_rect", 16, 16, 220, 38, 38, 2);
        checkRgb(sampler, "rounded_rect_center", 46, 16, 16, 185, 129, 2);
        checkRgb(sampler, "rounded_rect_corner_bg", 34, 4, 10, 20, 30, 2);
        checkRgb(sampler, "fill_circle", 76, 16, 37, 99, 235, 2);
        checkRgb(sampler, "translucent_blend", 16, 34, 133, 138, 143, 2);
        checkRgb(sampler, "stroke_line", 48, 42, 245, 158, 11, 2);
        final int apex = sampler.argb(48, 52);
        final int aa = (apex >>> 24) & 0xFF;
        final int ar = (apex >>> 16) & 0xFF;
        final int ab = apex & 0xFF;
        if (aa != 255 || ar <= 200 || ab <= 120) {
            throw new AssertionError("probe 'polyline_apex' at (48,52) got argb=0x" + Integer.toHexString(apex));
        }
        checkRgb(sampler, "single_point_polyline_dot", 84, 80, 251, 146, 60, 2);
        checkRgb(sampler, "clipped_rect_inside", 25, 80, 255, 255, 255, 2);
        checkRgb(sampler, "clipped_rect_outside", 50, 80, 10, 20, 30, 2);
        checkRgb(sampler, "post_restore_clip_rect", 60, 80, 56, 189, 248, 2);

        verifyAgainstSkiaGolden(sampler);
    }

    private static File findSkiaGoldenPng() {
        File dir = new File(System.getProperty("user.dir")).getAbsoluteFile();
        for (int depth = 0; depth < 8 && dir != null; depth++) {
            final File candidate = new File(dir, "packages/modules/canvas/skia/tests/goldens/parity_96x96.png");
            if (candidate.isFile()) {
                return candidate;
            }
            dir = dir.getParentFile();
        }
        return null;
    }

    private static void verifyAgainstSkiaGolden(PixelSampler sampler) {
        final File goldenFile = findSkiaGoldenPng();
        if (goldenFile == null) {
            throw new AssertionError("could not locate packages/modules/canvas/skia/tests/goldens/parity_96x96.png");
        }
        final BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inScaled = false;
        opts.inPreferredConfig = Bitmap.Config.ARGB_8888;
        final Bitmap ref = BitmapFactory.decodeFile(goldenFile.getAbsolutePath(), opts);
        if (ref == null || ref.getWidth() != WIDTH || ref.getHeight() != HEIGHT) {
            throw new AssertionError("unexpected golden PNG dimensions for " + goldenFile);
        }
        int diffPixels = 0;
        int majorOutliers = 0;
        long sumAbs = 0;
        for (int y = 0; y < HEIGHT; y++) {
            for (int x = 0; x < WIDTH; x++) {
                final int a = sampler.argb(x, y);
                final int b = ref.getPixel(x, y);
                final int da = Math.abs(((a >>> 24) & 0xFF) - ((b >>> 24) & 0xFF));
                final int dr = Math.abs(((a >>> 16) & 0xFF) - ((b >>> 16) & 0xFF));
                final int dg = Math.abs(((a >>> 8) & 0xFF) - ((b >>> 8) & 0xFF));
                final int db = Math.abs((a & 0xFF) - (b & 0xFF));
                final int maxCh = Math.max(Math.max(da, dr), Math.max(dg, db));
                if (maxCh > 2) {
                    diffPixels++;
                }
                if (maxCh > 32) {
                    majorOutliers++;
                }
                sumAbs += da + dr + dg + db;
            }
        }
        final int total = WIDTH * HEIGHT;
        final double diffRatio = (double) diffPixels / total;
        final double meanAbs = (double) sumAbs / (total * 4.0);
        // Cross-rasterizer perceptual ceiling: interior pixels must match and only AA edge pixels may differ slightly.
        if (diffRatio > 0.03 || majorOutliers > 64 || meanAbs > 1.5) {
            throw new AssertionError(
                    String.format(
                            "96x96 canvas parity drifted from Skia golden (%s): diffRatio=%.4f (%d/%d), majorOutliers=%d, meanAbs=%.3f",
                            goldenFile.getName(), diffRatio, diffPixels, total, majorOutliers, meanAbs));
        }
    }
}
