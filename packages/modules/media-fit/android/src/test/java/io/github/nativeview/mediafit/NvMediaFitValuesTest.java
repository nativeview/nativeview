package io.github.nativeview.mediafit;

import io.github.nativeview.mediafit.generated.NvMediaFitValues;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;

final class NvMediaFitValuesTest {
    @Test
    void imageFitConstantsMatchSharedValueSet() {
        assertEquals(0, NvMediaFitValues.ImageFit.COVER);
        assertEquals(1, NvMediaFitValues.ImageFit.CONTAIN);
        assertEquals(2, NvMediaFitValues.ImageFit.FILL);
        assertEquals(3, NvMediaFitValues.ImageFit.NONE);
        assertEquals(4, NvMediaFitValues.ImageFit.SCALE_DOWN);
    }

    @Test
    void imageSamplingConstantsMatchSharedValueSet() {
        assertEquals(0, NvMediaFitValues.ImageSampling.AUTO);
        assertEquals(1, NvMediaFitValues.ImageSampling.NEAREST);
        assertEquals(2, NvMediaFitValues.ImageSampling.LINEAR);
        assertEquals(3, NvMediaFitValues.ImageSampling.HIGH);
    }
}
