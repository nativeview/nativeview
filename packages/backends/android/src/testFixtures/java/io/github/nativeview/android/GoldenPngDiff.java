package io.github.nativeview.android;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import java.io.File;

/**
 * Shared Robolectric NATIVE golden PNG decoder and perceptual pixel-diff utility reused by
 * module parity fixtures ({@code canvas}, {@code charts}, etc.).
 */
public final class GoldenPngDiff {
    @FunctionalInterface
    public interface PixelSampler {
        /** Returns packed Android ARGB8888 ({@code a<<24 | r<<16 | g<<8 | b}) at {@code (x, y)}. */
        int argb(int x, int y);
    }

    private GoldenPngDiff() {}

    /** Walks up from {@code user.dir} to locate a repository-relative golden PNG file. */
    public static File findGolden(String repoRelativePath) {
        File dir = new File(System.getProperty("user.dir", ".")).getAbsoluteFile();
        for (int depth = 0; depth < 8 && dir != null; depth++) {
            final File candidate = new File(dir, repoRelativePath);
            if (candidate.isFile()) {
                return candidate;
            }
            dir = dir.getParentFile();
        }
        return null;
    }

    /** Decodes {@code goldenFile} unscaled into {@link Bitmap.Config#ARGB_8888}. */
    public static Bitmap decodeUnscaledArgb8888(File goldenFile) {
        final BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inScaled = false;
        opts.inPreferredConfig = Bitmap.Config.ARGB_8888;
        return BitmapFactory.decodeFile(goldenFile.getAbsolutePath(), opts);
    }

    /** Compares a {@link Bitmap} directly against a blessed Skia golden PNG. */
    public static void assertMatches(
            String label,
            Bitmap actual,
            String repoRelativeGoldenPath,
            int channelTol,
            int majorDelta,
            double maxDiffRatio,
            int maxMajorOutliers,
            double maxMeanAbs) {
        assertMatches(
                label,
                actual.getWidth(),
                actual.getHeight(),
                actual::getPixel,
                repoRelativeGoldenPath,
                channelTol,
                majorDelta,
                maxDiffRatio,
                maxMajorOutliers,
                maxMeanAbs);
    }

    /** Compares sampled ARGB8888 pixels against a blessed Skia golden PNG. */
    public static void assertMatches(
            String label,
            int width,
            int height,
            PixelSampler sampler,
            String repoRelativeGoldenPath,
            int channelTol,
            int majorDelta,
            double maxDiffRatio,
            int maxMajorOutliers,
            double maxMeanAbs) {
        final File goldenFile = findGolden(repoRelativeGoldenPath);
        if (goldenFile == null) {
            throw new AssertionError("Missing Skia golden PNG: " + repoRelativeGoldenPath);
        }
        final Bitmap ref = decodeUnscaledArgb8888(goldenFile);
        if (ref == null || ref.getWidth() != width || ref.getHeight() != height) {
            throw new AssertionError(
                    "Unexpected golden PNG dimensions for " + goldenFile.getAbsolutePath()
                            + " (expected " + width + "x" + height + ")");
        }
        int diffPixels = 0;
        int majorOutliers = 0;
        long sumAbs = 0;
        for (int y = 0; y < height; y++) {
            for (int x = 0; x < width; x++) {
                final int a = sampler.argb(x, y);
                final int b = ref.getPixel(x, y);
                final int da = Math.abs(((a >>> 24) & 0xFF) - ((b >>> 24) & 0xFF));
                final int dr = Math.abs(((a >>> 16) & 0xFF) - ((b >>> 16) & 0xFF));
                final int dg = Math.abs(((a >>> 8) & 0xFF) - ((b >>> 8) & 0xFF));
                final int db = Math.abs((a & 0xFF) - (b & 0xFF));
                final int maxCh = Math.max(Math.max(da, dr), Math.max(dg, db));
                if (maxCh > channelTol) {
                    diffPixels++;
                }
                if (maxCh > majorDelta) {
                    majorOutliers++;
                }
                sumAbs += da + dr + dg + db;
            }
        }
        final int total = width * height;
        final double diffRatio = (double) diffPixels / total;
        final double meanAbs = (double) sumAbs / (total * 4.0);
        if (diffRatio > maxDiffRatio || majorOutliers > maxMajorOutliers || meanAbs > maxMeanAbs) {
            throw new AssertionError(
                    String.format(
                            "%s parity drifted from Skia golden (%s): diffRatio=%.4f (%d/%d, max=%.4f), majorOutliers=%d (max=%d), meanAbs=%.3f (max=%.3f)",
                            label, goldenFile.getName(), diffRatio, diffPixels, total, maxDiffRatio,
                            majorOutliers, maxMajorOutliers, meanAbs, maxMeanAbs));
        }
    }
}
