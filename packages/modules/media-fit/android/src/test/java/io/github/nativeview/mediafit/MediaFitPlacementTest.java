package io.github.nativeview.mediafit;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;

import io.github.nativeview.mediafit.generated.NvMediaFitValues.ImageFit;
import io.github.nativeview.mediafit.generated.NvMediaFitValues.ImageSampling;
import org.junit.jupiter.api.Test;

final class MediaFitPlacementTest {
    @Test
    void coversAllFitModesAndInvalidGuards() {
        assertNull(MediaFitPlacement.compute(0f, 0f, 0f, 100f, 100, 100, ImageFit.COVER));
        assertNull(MediaFitPlacement.compute(0f, 0f, Float.NaN, 100f, 100, 100, ImageFit.CONTAIN));

        final MediaFitPlacement.Placement contain =
                MediaFitPlacement.compute(0f, 0f, 340f, 192f, 360, 640, ImageFit.CONTAIN);
        assertNotNull(contain);
        assertEquals(108f, contain.dstW, 0.01f);
        assertEquals(192f, contain.dstH, 0.01f);
        assertEquals(116f, contain.dstX, 0.01f);

        final MediaFitPlacement.Placement scaleDownSmall =
                MediaFitPlacement.compute(0f, 0f, 340f, 192f, 96, 96, ImageFit.SCALE_DOWN);
        assertNotNull(scaleDownSmall);
        assertEquals(96f, scaleDownSmall.dstW, 0.01f);
        assertEquals(96f, scaleDownSmall.dstH, 0.01f);
        assertEquals(122f, scaleDownSmall.dstX, 0.01f);

        final MediaFitPlacement.Placement noneClip =
                MediaFitPlacement.compute(0f, 0f, 180f, 260f, 640, 360, ImageFit.NONE);
        assertNotNull(noneClip);
        assertEquals(180f, noneClip.dstW, 0.01f);
        assertEquals(260f, noneClip.dstH, 0.01f);
        assertEquals(230f, noneClip.srcX, 0.01f);
        assertEquals(50f, noneClip.srcY, 0.01f);
    }

    @Test
    void scaledDimensionsAndSamplingMatchRustAndSwift() {
        final MediaFitPlacement.Dimensions d = MediaFitPlacement.computeScaledDimensions(360, 640, 256);
        assertEquals(144, d.width);
        assertEquals(256, d.height);

        final MediaFitPlacement.Placement scaled =
                MediaFitPlacement.computeScaled(0f, 0f, 340f, 192f, 360, 640, d.width, d.height, ImageFit.COVER);
        assertNotNull(scaled);
        assertEquals(340f, scaled.dstW, 0.01f);
        assertEquals(192f, scaled.dstH, 0.01f);
        assertEquals(144f, scaled.srcW, 0.01f);

        assertEquals(
                MediaFitPlacement.ResolvedSampling.LINEAR,
                MediaFitPlacement.resolveSamplingMode(ImageSampling.AUTO, false, false));
        assertEquals(
                MediaFitPlacement.ResolvedSampling.CUBIC,
                MediaFitPlacement.resolveSamplingMode(ImageSampling.HIGH, false, false));
        assertEquals(
                MediaFitPlacement.ResolvedSampling.TRILINEAR,
                MediaFitPlacement.resolveSamplingMode(ImageSampling.HIGH, false, true));
        assertEquals(
                MediaFitPlacement.ResolvedSampling.NEAREST,
                MediaFitPlacement.resolveSamplingMode(ImageSampling.AUTO, true, false));
    }
}
