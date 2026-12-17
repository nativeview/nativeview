package io.github.nativeview.mediafit;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.nativeview.mediafit.generated.NvMediaFitValues.ImageFit;
import io.github.nativeview.mediafit.generated.NvMediaFitValues.ImageSampling;
import org.junit.jupiter.api.Test;

final class MediaFitPlacementTest {
    private static boolean near(float a, float b) {
        return Math.abs(a - b) <= 2e-3f * Math.max(1f, Math.abs(b));
    }

    /** Replays the Rust-blessed {@code tests/golden/framing.txt} cases (cross-language parity). */
    @Test
    void framingFixtureMatchesRust() throws java.io.IOException {
        final java.nio.file.Path fixture = java.nio.file.Paths.get("..", "tests", "golden", "framing.txt");
        int cases = 0;
        for (String line : java.nio.file.Files.readAllLines(fixture)) {
            if (line.isEmpty() || line.startsWith("#")) continue;
            final String[] halves = line.split("\\|");
            final String[] in = halves[0].trim().split(" ");
            final String[] out = halves[1].trim().split(" ");
            final float[] v = new float[in.length];
            for (int i = 0; i < in.length; i++) v[i] = Float.parseFloat(in[i]);
            final MediaFitPlacement.Framing framing =
                    new MediaFitPlacement.Framing((int) v[6], v[7], v[8], v[9], v[10], v[11], v[12]);
            final MediaFitPlacement.Placement p = MediaFitPlacement.compute(v[0], v[1], v[2], v[3], v[4], v[5], framing);
            if (out[0].equals("none")) {
                assertNull(p, line);
            } else {
                assertNotNull(p, line);
                final float[] got = p.values();
                for (int i = 0; i < 12; i++) {
                    final float want = Float.parseFloat(out[i]);
                    assertTrue(near(got[i], want), "[" + i + "] " + got[i] + " != " + want + ": " + line);
                }
            }
            cases++;
        }
        assertTrue(cases >= 90, "fixture cases: " + cases);
    }

    @Test
    void computeFramesViewBoxesPositionsAndRejectsInvalidInputs() {
        final MediaFitPlacement.Placement cover = MediaFitPlacement.compute(
                10f, 20f, 100f, 100f, 200f, 100f, MediaFitPlacement.Framing.of(ImageFit.COVER));
        assertEquals(new MediaFitPlacement.Placement(50f, 0f, 100f, 100f, 10f, 20f, 100f, 100f, -40f, 20f, 200f, 100f), cover);
        final MediaFitPlacement.Framing half =
                new MediaFitPlacement.Framing(ImageFit.COVER, 0f, 0.5f, 0.5f, 0f, 0.5f, 1f);
        final MediaFitPlacement.Placement right = MediaFitPlacement.compute(0f, 0f, 100f, 50f, 200f, 100f, half);
        assertNotNull(right);
        assertEquals(100f, right.srcX);
        assertEquals(-100f, right.imageX);
        assertFalse(half.isPlain());
        assertTrue(MediaFitPlacement.Framing.of(ImageFit.FILL).isPlain());
        assertTrue(new MediaFitPlacement.Framing(ImageFit.FILL, Float.NaN, 0.5f, Float.NaN, 0f, 1f, 1f).isPlain());
        assertEquals(400f, half.decodeTarget(200f, 100f)[0]);
        assertEquals(100f, half.decodeTarget(200f, 100f)[1]);

        final MediaFitPlacement.Framing fill = MediaFitPlacement.Framing.of(ImageFit.FILL);
        assertNull(MediaFitPlacement.compute(Float.NaN, 0f, 100f, 100f, 10f, 10f, fill));
        assertNull(MediaFitPlacement.compute(0f, Float.POSITIVE_INFINITY, 100f, 100f, 10f, 10f, fill));
        assertNull(MediaFitPlacement.compute(0f, 0f, 0f, 100f, 10f, 10f, fill));
        assertNull(MediaFitPlacement.compute(0f, 0f, 100f, 100f, 0f, 10f, fill));
        assertNull(MediaFitPlacement.compute(Float.MAX_VALUE, 0f, Float.MAX_VALUE, 100f, 100f, 100f,
                MediaFitPlacement.Framing.of(ImageFit.CONTAIN)));
        assertNull(MediaFitPlacement.compute(0f, 0f, 100f, 100f, 10f, 10f,
                new MediaFitPlacement.Framing(ImageFit.COVER, 0.5f, 0.5f, 0f, 0f, 0f, 1f)));
    }

    @Test
    void computeScaledMapsSourceCoordinatesIntoDecodedTexture() {
        final MediaFitPlacement.Framing cover = MediaFitPlacement.Framing.of(ImageFit.COVER);
        final MediaFitPlacement.Placement scaled =
                MediaFitPlacement.computeScaled(0f, 0f, 100f, 100f, 400, 200, 200, 100, cover);
        assertNotNull(scaled);
        assertEquals(50f, scaled.srcX);
        assertEquals(100f, scaled.srcW);
        assertEquals(100f, scaled.srcH);
        assertEquals(-50f, scaled.imageX);
        assertNull(MediaFitPlacement.computeScaled(0f, 0f, 100f, 100f, 400, 200, 0, 100, cover));
        assertNull(MediaFitPlacement.computeScaled(0f, 0f, 100f, 100f, 0, 200, 10, 100, cover));
    }

    @Test
    void computeScaledDimensionsCoversLandscapeNoUpscaleGuardsAndOnePxFloor() {
        // Landscape (natW >= natH) and portrait (natH > natW).
        assertEquals(new MediaFitPlacement.Dimensions(512, 256), MediaFitPlacement.computeScaledDimensions(4000, 2000, 512));
        assertEquals(new MediaFitPlacement.Dimensions(256, 512), MediaFitPlacement.computeScaledDimensions(2000, 4000, 512));
        assertEquals(new MediaFitPlacement.Dimensions(256, 256), MediaFitPlacement.computeScaledDimensions(1024, 1024, 256));

        // Never upscales when max(natW, natH) <= maxEdge.
        assertEquals(new MediaFitPlacement.Dimensions(100, 50), MediaFitPlacement.computeScaledDimensions(100, 50, 512));
        assertEquals(new MediaFitPlacement.Dimensions(512, 256), MediaFitPlacement.computeScaledDimensions(512, 256, 512));

        // <= 0 guards return input dimensions unchanged.
        assertEquals(new MediaFitPlacement.Dimensions(100, 50), MediaFitPlacement.computeScaledDimensions(100, 50, 0));
        assertEquals(new MediaFitPlacement.Dimensions(100, 50), MediaFitPlacement.computeScaledDimensions(100, 50, -16));
        assertEquals(new MediaFitPlacement.Dimensions(0, 50), MediaFitPlacement.computeScaledDimensions(0, 50, 128));
        assertEquals(new MediaFitPlacement.Dimensions(100, -5), MediaFitPlacement.computeScaledDimensions(100, -5, 128));

        // Extreme aspect ratio preserves 1-px floor on minor axis in both orientations.
        assertEquals(new MediaFitPlacement.Dimensions(64, 1), MediaFitPlacement.computeScaledDimensions(10000, 1, 64));
        assertEquals(new MediaFitPlacement.Dimensions(1, 64), MediaFitPlacement.computeScaledDimensions(1, 10000, 64));
    }

    @Test
    void resolveSamplingModeCoversAllIntents() {
        // NEAREST ignores exact/minifying flags.
        assertEquals(MediaFitPlacement.ResolvedSampling.NEAREST, MediaFitPlacement.resolveSamplingMode(ImageSampling.NEAREST, false, false));
        assertEquals(MediaFitPlacement.ResolvedSampling.NEAREST, MediaFitPlacement.resolveSamplingMode(ImageSampling.NEAREST, false, true));
        assertEquals(MediaFitPlacement.ResolvedSampling.NEAREST, MediaFitPlacement.resolveSamplingMode(ImageSampling.NEAREST, true, false));
        assertEquals(MediaFitPlacement.ResolvedSampling.NEAREST, MediaFitPlacement.resolveSamplingMode(ImageSampling.NEAREST, true, true));

        // LINEAR ignores exact/minifying flags.
        assertEquals(MediaFitPlacement.ResolvedSampling.LINEAR, MediaFitPlacement.resolveSamplingMode(ImageSampling.LINEAR, false, false));
        assertEquals(MediaFitPlacement.ResolvedSampling.LINEAR, MediaFitPlacement.resolveSamplingMode(ImageSampling.LINEAR, false, true));
        assertEquals(MediaFitPlacement.ResolvedSampling.LINEAR, MediaFitPlacement.resolveSamplingMode(ImageSampling.LINEAR, true, false));
        assertEquals(MediaFitPlacement.ResolvedSampling.LINEAR, MediaFitPlacement.resolveSamplingMode(ImageSampling.LINEAR, true, true));

        // AUTO: exact -> NEAREST, minifying -> TRILINEAR, magnifying -> LINEAR.
        assertEquals(MediaFitPlacement.ResolvedSampling.NEAREST, MediaFitPlacement.resolveSamplingMode(ImageSampling.AUTO, true, false));
        assertEquals(MediaFitPlacement.ResolvedSampling.NEAREST, MediaFitPlacement.resolveSamplingMode(ImageSampling.AUTO, true, true));
        assertEquals(MediaFitPlacement.ResolvedSampling.TRILINEAR, MediaFitPlacement.resolveSamplingMode(ImageSampling.AUTO, false, true));
        assertEquals(MediaFitPlacement.ResolvedSampling.LINEAR, MediaFitPlacement.resolveSamplingMode(ImageSampling.AUTO, false, false));

        // HIGH: exact -> NEAREST, minifying -> TRILINEAR, magnifying -> CUBIC.
        assertEquals(MediaFitPlacement.ResolvedSampling.NEAREST, MediaFitPlacement.resolveSamplingMode(ImageSampling.HIGH, true, false));
        assertEquals(MediaFitPlacement.ResolvedSampling.NEAREST, MediaFitPlacement.resolveSamplingMode(ImageSampling.HIGH, true, true));
        assertEquals(MediaFitPlacement.ResolvedSampling.TRILINEAR, MediaFitPlacement.resolveSamplingMode(ImageSampling.HIGH, false, true));
        assertEquals(MediaFitPlacement.ResolvedSampling.CUBIC, MediaFitPlacement.resolveSamplingMode(ImageSampling.HIGH, false, false));
    }

    @Test
    void computeMatrixSamplingFlagsMatchesRustTolerancesAndMutualExclusivity() {
        // Exact 1:1 draw and within < 0.01px tolerance.
        assertEquals(
                new MediaFitPlacement.SamplingFlags(true, false),
                MediaFitPlacement.computeMatrixSamplingFlags(96f, 96f, 96f, 96f));
        assertEquals(
                new MediaFitPlacement.SamplingFlags(true, false),
                MediaFitPlacement.computeMatrixSamplingFlags(100f, 100f, 99.995f, 100.005f));

        // Sub-pixel shrink (0.01 <= delta <= 0.5): neither exact nor minifying; mutually exclusive.
        assertEquals(
                new MediaFitPlacement.SamplingFlags(false, false),
                MediaFitPlacement.computeMatrixSamplingFlags(100f, 100f, 99.98f, 100f));
        assertEquals(
                new MediaFitPlacement.SamplingFlags(false, false),
                MediaFitPlacement.computeMatrixSamplingFlags(100f, 100f, 99.8f, 99.8f));
        assertEquals(
                new MediaFitPlacement.SamplingFlags(false, false),
                MediaFitPlacement.computeMatrixSamplingFlags(100f, 100f, 99.5f, 100f));

        // Sweep across the sub-pixel shrink boundary to prove isExact and isMinifying never overlap.
        for (int i = 0; i <= 120; i++) {
            final float dst = 99.0f + i * 0.01f;
            final MediaFitPlacement.SamplingFlags flags =
                    MediaFitPlacement.computeMatrixSamplingFlags(100f, 100f, dst, dst);
            assertFalse(flags.isExact && flags.isMinifying, "flags must be mutually exclusive at dst=" + dst);
        }

        // Minifying when dstPhys + 0.5 < src on either axis.
        assertEquals(
                new MediaFitPlacement.SamplingFlags(false, true),
                MediaFitPlacement.computeMatrixSamplingFlags(100f, 100f, 99.4f, 100f));
        assertEquals(
                new MediaFitPlacement.SamplingFlags(false, true),
                MediaFitPlacement.computeMatrixSamplingFlags(100f, 100f, 100f, 99.4f));
        assertEquals(
                new MediaFitPlacement.SamplingFlags(false, true),
                MediaFitPlacement.computeMatrixSamplingFlags(640f, 360f, 340f, 192f));

        // Magnifying: neither exact nor minifying.
        assertEquals(
                new MediaFitPlacement.SamplingFlags(false, false),
                MediaFitPlacement.computeMatrixSamplingFlags(96f, 96f, 340f, 192f));

        // Invalid / zero / negative / degenerate / non-finite dimensions return (false, false).
        final MediaFitPlacement.SamplingFlags none = new MediaFitPlacement.SamplingFlags(false, false);
        assertEquals(none, MediaFitPlacement.computeMatrixSamplingFlags(0f, 100f, 100f, 100f));
        assertEquals(none, MediaFitPlacement.computeMatrixSamplingFlags(100f, -1f, 100f, 100f));
        assertEquals(none, MediaFitPlacement.computeMatrixSamplingFlags(100f, 100f, 0f, 100f));
        assertEquals(none, MediaFitPlacement.computeMatrixSamplingFlags(100f, 100f, 1e-5f, 100f));
        assertEquals(none, MediaFitPlacement.computeMatrixSamplingFlags(100f, 100f, 100f, -10f));
        assertEquals(none, MediaFitPlacement.computeMatrixSamplingFlags(Float.NaN, 100f, 100f, 100f));
        assertEquals(none, MediaFitPlacement.computeMatrixSamplingFlags(100f, 100f, Float.POSITIVE_INFINITY, 100f));
        assertEquals(none, MediaFitPlacement.computeMatrixSamplingFlags(100f, 100f, 100f, Float.NEGATIVE_INFINITY));
    }

    @Test
    void valueTypesImplementEqualsHashCodeAndToString() {
        final MediaFitPlacement.SamplingFlags sf1 = new MediaFitPlacement.SamplingFlags(true, false);
        final MediaFitPlacement.SamplingFlags sf2 = new MediaFitPlacement.SamplingFlags(true, false);
        final MediaFitPlacement.SamplingFlags sf3 = new MediaFitPlacement.SamplingFlags(false, true);
        assertEquals(sf1, sf1);
        assertEquals(sf1, sf2);
        assertEquals(sf1.hashCode(), sf2.hashCode());
        assertNotEquals(sf1, sf3);
        assertNotEquals(sf1, null);
        assertNotEquals(sf1, "SamplingFlags");
        assertTrue(sf1.toString().contains("isExact=true") && sf1.toString().contains("isMinifying=false"));
        final MediaFitPlacement.Dimensions d1 = new MediaFitPlacement.Dimensions(144, 256);
        final MediaFitPlacement.Dimensions d2 = new MediaFitPlacement.Dimensions(144, 256);
        final MediaFitPlacement.Dimensions d3 = new MediaFitPlacement.Dimensions(256, 144);
        assertEquals(d1, d1);
        assertEquals(d1, d2);
        assertEquals(d1.hashCode(), d2.hashCode());
        assertNotEquals(d1, d3);
        assertNotEquals(d1, null);
        assertNotEquals(d1, "Dimensions");
        assertTrue(d1.toString().contains("144") && d1.toString().contains("256"));

        final MediaFitPlacement.Placement p1 =
                new MediaFitPlacement.Placement(1f, 2f, 3f, 4f, 5f, 6f, 7f, 8f, 9f, 10f, 11f, 12f);
        final MediaFitPlacement.Placement p2 =
                new MediaFitPlacement.Placement(1f, 2f, 3f, 4f, 5f, 6f, 7f, 8f, 9f, 10f, 11f, 12f);
        final MediaFitPlacement.Placement p3 =
                new MediaFitPlacement.Placement(1f, 2f, 3f, 4f, 5f, 6f, 7f, 8f, 9f, 10f, 11f, 13f);
        assertEquals(p1, p1);
        assertEquals(p1, p2);
        assertEquals(p1.hashCode(), p2.hashCode());
        assertNotEquals(p1, p3);
        assertNotEquals(p1, null);
        assertNotEquals(p1, d1);
        assertTrue(p1.toString().contains("1.0") && p1.toString().contains("12.0"));

        final MediaFitPlacement.Framing f1 = new MediaFitPlacement.Framing(ImageFit.COVER, 0f, 1f, 0.25f, 0f, 0.5f, 1f);
        final MediaFitPlacement.Framing f2 = new MediaFitPlacement.Framing(ImageFit.COVER, 0f, 1f, 0.25f, 0f, 0.5f, 1f);
        assertEquals(f1, f2);
        assertEquals(f1.hashCode(), f2.hashCode());
        assertNotEquals(f1, MediaFitPlacement.Framing.of(ImageFit.COVER));
        assertTrue(f1.toString().contains("fit=0"));
    }
}
