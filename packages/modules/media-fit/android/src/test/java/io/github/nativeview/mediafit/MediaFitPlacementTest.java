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
    @Test
    void computeCoversAllFiveFitModes() {
        // FILL: stretches full source to exact destination rect.
        final MediaFitPlacement.Placement fill =
                MediaFitPlacement.compute(10f, 20f, 340f, 192f, 360, 640, ImageFit.FILL);
        assertEquals(new MediaFitPlacement.Placement(0f, 0f, 360f, 640f, 10f, 20f, 340f, 192f), fill);

        // CONTAIN: letterboxes portrait image inside landscape box.
        final MediaFitPlacement.Placement contain =
                MediaFitPlacement.compute(0f, 0f, 340f, 192f, 360, 640, ImageFit.CONTAIN);
        assertNotNull(contain);
        assertEquals(0f, contain.srcX, 0.001f);
        assertEquals(0f, contain.srcY, 0.001f);
        assertEquals(360f, contain.srcW, 0.001f);
        assertEquals(640f, contain.srcH, 0.001f);
        assertEquals(116f, contain.dstX, 0.01f);
        assertEquals(0f, contain.dstY, 0.01f);
        assertEquals(108f, contain.dstW, 0.01f);
        assertEquals(192f, contain.dstH, 0.01f);

        // Direct COVER: fills destination box and center-crops excess source pixels.
        final MediaFitPlacement.Placement cover =
                MediaFitPlacement.compute(10f, 20f, 100f, 100f, 200, 100, ImageFit.COVER);
        assertEquals(new MediaFitPlacement.Placement(50f, 0f, 100f, 100f, 10f, 20f, 100f, 100f), cover);

        // SCALE_DOWN when image fits inside box: acts as NONE (centered, unscaled).
        final MediaFitPlacement.Placement scaleDownSmall =
                MediaFitPlacement.compute(0f, 0f, 340f, 192f, 96, 96, ImageFit.SCALE_DOWN);
        assertEquals(new MediaFitPlacement.Placement(0f, 0f, 96f, 96f, 122f, 48f, 96f, 96f), scaleDownSmall);

        // SCALE_DOWN when image is oversized: acts identically to CONTAIN.
        final MediaFitPlacement.Placement scaleDownLarge =
                MediaFitPlacement.compute(0f, 0f, 340f, 192f, 360, 640, ImageFit.SCALE_DOWN);
        assertEquals(contain, scaleDownLarge);

        // NONE with oversized image: clips to destination bounds and crops centered source window.
        final MediaFitPlacement.Placement noneClip =
                MediaFitPlacement.compute(0f, 0f, 180f, 260f, 640, 360, ImageFit.NONE);
        assertEquals(new MediaFitPlacement.Placement(230f, 50f, 180f, 260f, 0f, 0f, 180f, 260f), noneClip);
    }

    @Test
    void computeAndComputeScaledRejectInvalidAndOverflowInputs() {
        // Zero / negative / NaN / Inf destination and image dimensions.
        assertNull(MediaFitPlacement.compute(0f, 0f, 0f, 100f, 100, 100, ImageFit.COVER));
        assertNull(MediaFitPlacement.compute(0f, 0f, 100f, 0f, 100, 100, ImageFit.COVER));
        assertNull(MediaFitPlacement.compute(0f, 0f, -10f, 100f, 100, 100, ImageFit.FILL));
        assertNull(MediaFitPlacement.compute(0f, 0f, 100f, -10f, 100, 100, ImageFit.CONTAIN));
        assertNull(MediaFitPlacement.compute(0f, 0f, 100f, 100f, 0, 100, ImageFit.COVER));
        assertNull(MediaFitPlacement.compute(0f, 0f, 100f, 100f, 100, -5, ImageFit.COVER));
        assertNull(MediaFitPlacement.compute(Float.NaN, 0f, 100f, 100f, 100, 100, ImageFit.FILL));
        assertNull(MediaFitPlacement.compute(0f, Float.POSITIVE_INFINITY, 100f, 100f, 100, 100, ImageFit.FILL));
        assertNull(MediaFitPlacement.compute(0f, 0f, Float.NaN, 100f, 100, 100, ImageFit.CONTAIN));
        assertNull(MediaFitPlacement.compute(0f, 0f, 100f, Float.NEGATIVE_INFINITY, 100, 100, ImageFit.NONE));

        // Finite-input overflow guards must return null rather than NaN/+Inf.
        for (int fit : new int[] {ImageFit.NONE, ImageFit.CONTAIN, ImageFit.SCALE_DOWN}) {
            assertNull(MediaFitPlacement.compute(Float.MAX_VALUE, 0f, Float.MAX_VALUE, 100f, 100, 100, fit));
        }
        assertNull(MediaFitPlacement.compute(Float.MAX_VALUE, Float.MAX_VALUE, 1e-30f, 1e-30f, 10, 10, ImageFit.NONE));

        final MediaFitPlacement.Placement extremeCover =
                MediaFitPlacement.compute(0f, 0f, Float.MAX_VALUE, 1e-30f, 1, 1, ImageFit.COVER);
        assertNotNull(extremeCover);
        assertTrue(Float.isFinite(extremeCover.srcW) && Float.isFinite(extremeCover.srcH));

        // computeScaled decoded-dimension guards.
        assertNull(MediaFitPlacement.computeScaled(0f, 0f, 100f, 100f, 400, 200, 0, 100, ImageFit.COVER));
        assertNull(MediaFitPlacement.computeScaled(0f, 0f, 100f, 100f, 400, 200, 100, -1, ImageFit.COVER));
    }

    @Test
    void computeScaledMapsSourceCoordinatesIntoDecodedTexture() {
        // 360x640 natural -> 144x256 decoded (0.4x) rendered COVER into 340x192.
        final MediaFitPlacement.Dimensions d = MediaFitPlacement.computeScaledDimensions(360, 640, 256);
        assertEquals(new MediaFitPlacement.Dimensions(144, 256), d);

        final MediaFitPlacement.Placement scaled =
                MediaFitPlacement.computeScaled(0f, 0f, 340f, 192f, 360, 640, d.width, d.height, ImageFit.COVER);
        assertNotNull(scaled);
        final float expectedBaseSrcH = 192f / (340f / 360f);
        final float expectedBaseSrcY = (640f - expectedBaseSrcH) * 0.5f;
        final float sy = 256f / 640f;
        assertEquals(0f, scaled.srcX, 0.001f);
        assertEquals(expectedBaseSrcY * sy, scaled.srcY, 0.001f);
        assertEquals(144f, scaled.srcW, 0.001f);
        assertEquals(expectedBaseSrcH * sy, scaled.srcH, 0.001f);
        assertEquals(0f, scaled.dstX, 0.001f);
        assertEquals(0f, scaled.dstY, 0.001f);
        assertEquals(340f, scaled.dstW, 0.001f);
        assertEquals(192f, scaled.dstH, 0.001f);

        // Exact-ratio sanity check: 400x200 -> 200x100 into 100x100 COVER.
        final MediaFitPlacement.Placement half =
                MediaFitPlacement.computeScaled(5f, 10f, 100f, 100f, 400, 200, 200, 100, ImageFit.COVER);
        assertEquals(new MediaFitPlacement.Placement(50f, 0f, 100f, 100f, 5f, 10f, 100f, 100f), half);

        // Identity decoded == natural returns exact base placement.
        final MediaFitPlacement.Placement same =
                MediaFitPlacement.computeScaled(5f, 10f, 100f, 100f, 200, 100, 200, 100, ImageFit.COVER);
        assertEquals(MediaFitPlacement.compute(5f, 10f, 100f, 100f, 200, 100, ImageFit.COVER), same);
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
    void unclippedDestRectCoversAllFiveModesAndInvalidInputs() {
        assertEquals(
                new MediaFitPlacement.Rect(0f, 0f, 100f, 60f),
                MediaFitPlacement.unclippedDestRect(100f, 60f, 200f, 100f, ImageFit.FILL));
        assertEquals(
                new MediaFitPlacement.Rect(0f, 25f, 100f, 50f),
                MediaFitPlacement.unclippedDestRect(100f, 100f, 200f, 100f, ImageFit.CONTAIN));
        assertEquals(
                new MediaFitPlacement.Rect(-50f, 0f, 200f, 100f),
                MediaFitPlacement.unclippedDestRect(100f, 100f, 200f, 100f, ImageFit.COVER));
        assertEquals(
                new MediaFitPlacement.Rect(-100f, -50f, 300f, 200f),
                MediaFitPlacement.unclippedDestRect(100f, 100f, 300f, 200f, ImageFit.NONE));
        assertEquals(
                new MediaFitPlacement.Rect(30f, 40f, 40f, 20f),
                MediaFitPlacement.unclippedDestRect(100f, 100f, 40f, 20f, ImageFit.NONE));
        assertEquals(
                new MediaFitPlacement.Rect(0f, 25f, 100f, 50f),
                MediaFitPlacement.unclippedDestRect(100f, 100f, 200f, 100f, ImageFit.SCALE_DOWN));
        assertEquals(
                new MediaFitPlacement.Rect(30f, 40f, 40f, 20f),
                MediaFitPlacement.unclippedDestRect(100f, 100f, 40f, 20f, ImageFit.SCALE_DOWN));

        // Zero, negative, non-finite, and overflowing inputs return null.
        assertNull(MediaFitPlacement.unclippedDestRect(0f, 100f, 50f, 50f, ImageFit.COVER));
        assertNull(MediaFitPlacement.unclippedDestRect(100f, 0f, 50f, 50f, ImageFit.COVER));
        assertNull(MediaFitPlacement.unclippedDestRect(100f, 100f, 0f, 50f, ImageFit.COVER));
        assertNull(MediaFitPlacement.unclippedDestRect(-10f, 100f, 50f, 50f, ImageFit.COVER));
        assertNull(MediaFitPlacement.unclippedDestRect(100f, -10f, 50f, 50f, ImageFit.CONTAIN));
        assertNull(MediaFitPlacement.unclippedDestRect(100f, 100f, -50f, 50f, ImageFit.FILL));
        assertNull(MediaFitPlacement.unclippedDestRect(100f, 100f, 50f, -50f, ImageFit.NONE));
        assertNull(MediaFitPlacement.unclippedDestRect(Float.NaN, 100f, 50f, 50f, ImageFit.COVER));
        assertNull(MediaFitPlacement.unclippedDestRect(100f, 100f, Float.POSITIVE_INFINITY, 50f, ImageFit.NONE));
        assertNull(MediaFitPlacement.unclippedDestRect(Float.NEGATIVE_INFINITY, 100f, 50f, 50f, ImageFit.COVER));
        assertNull(MediaFitPlacement.unclippedDestRect(100f, 100f, 50f, Float.NEGATIVE_INFINITY, ImageFit.CONTAIN));
        assertNull(MediaFitPlacement.unclippedDestRect(Float.MAX_VALUE, 100f, 1e-30f, 50f, ImageFit.COVER));
        assertNull(MediaFitPlacement.unclippedDestRect(Float.MAX_VALUE, Float.MAX_VALUE, 1e-30f, 1e-30f, ImageFit.CONTAIN));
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

        final MediaFitPlacement.Rect r1 = new MediaFitPlacement.Rect(1f, 2f, 3f, 4f);
        final MediaFitPlacement.Rect r2 = new MediaFitPlacement.Rect(1f, 2f, 3f, 4f);
        final MediaFitPlacement.Rect r3 = new MediaFitPlacement.Rect(1f, 2f, 3f, 5f);
        assertEquals(r1, r1);
        assertEquals(r1, r2);
        assertEquals(r1.hashCode(), r2.hashCode());
        assertNotEquals(r1, r3);
        assertNotEquals(r1, null);
        assertNotEquals(r1, d1);
        assertTrue(r1.toString().contains("x=1.0") && r1.toString().contains("h=4.0"));

        final MediaFitPlacement.Placement p1 =
                new MediaFitPlacement.Placement(1f, 2f, 3f, 4f, 5f, 6f, 7f, 8f);
        final MediaFitPlacement.Placement p2 =
                new MediaFitPlacement.Placement(1f, 2f, 3f, 4f, 5f, 6f, 7f, 8f);
        final MediaFitPlacement.Placement p3 =
                new MediaFitPlacement.Placement(1f, 2f, 3f, 4f, 5f, 6f, 7f, 9f);
        assertEquals(p1, p1);
        assertEquals(p1, p2);
        assertEquals(p1.hashCode(), p2.hashCode());
        assertNotEquals(p1, p3);
        assertNotEquals(p1, null);
        assertNotEquals(p1, r1);
        assertTrue(p1.toString().contains("srcX=1.0") && p1.toString().contains("dstH=8.0"));
    }
}
