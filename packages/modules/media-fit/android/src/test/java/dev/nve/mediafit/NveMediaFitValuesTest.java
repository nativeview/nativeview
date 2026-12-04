package dev.nve.mediafit;

import dev.nve.mediafit.generated.NveMediaFitValues;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;

final class NveMediaFitValuesTest {
    @Test
    void imageFitConstantsMatchSharedValueSet() {
        assertEquals(0, NveMediaFitValues.ImageFit.COVER);
        assertEquals(1, NveMediaFitValues.ImageFit.CONTAIN);
        assertEquals(2, NveMediaFitValues.ImageFit.FILL);
        assertEquals(3, NveMediaFitValues.ImageFit.NONE);
        assertEquals(4, NveMediaFitValues.ImageFit.SCALE_DOWN);
    }

    @Test
    void imageSamplingConstantsMatchSharedValueSet() {
        assertEquals(0, NveMediaFitValues.ImageSampling.AUTO);
        assertEquals(1, NveMediaFitValues.ImageSampling.NEAREST);
        assertEquals(2, NveMediaFitValues.ImageSampling.LINEAR);
        assertEquals(3, NveMediaFitValues.ImageSampling.HIGH);
    }
}
