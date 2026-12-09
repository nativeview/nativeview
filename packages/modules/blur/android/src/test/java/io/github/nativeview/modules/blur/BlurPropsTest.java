package io.github.nativeview.modules.blur;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.nativeview.modules.blur.generated.NvBlurTables.Values.BlurMaterial;
import org.junit.jupiter.api.Test;

final class BlurPropsTest {
    @Test
    void materialBaseRadiiAndWireDiscriminantsMatchRustSpec() {
        assertEquals(0, BlurMaterial.ULTRA_THIN);
        assertEquals(1, BlurMaterial.THIN);
        assertEquals(2, BlurMaterial.REGULAR);
        assertEquals(3, BlurMaterial.THICK);
        assertEquals(4, BlurMaterial.CHROME);
        assertEquals(5, BlurMaterial.SYSTEM_MATERIAL);

        assertEquals(6.0f, BlurProps.baseBlurRadiusDp(BlurMaterial.ULTRA_THIN), 1e-4f);
        assertEquals(10.0f, BlurProps.baseBlurRadiusDp(BlurMaterial.THIN), 1e-4f);
        assertEquals(16.0f, BlurProps.baseBlurRadiusDp(BlurMaterial.REGULAR), 1e-4f);
        assertEquals(24.0f, BlurProps.baseBlurRadiusDp(BlurMaterial.THICK), 1e-4f);
        assertEquals(20.0f, BlurProps.baseBlurRadiusDp(BlurMaterial.CHROME), 1e-4f);
        assertEquals(18.0f, BlurProps.baseBlurRadiusDp(BlurMaterial.SYSTEM_MATERIAL), 1e-4f);
        assertEquals(BlurMaterial.REGULAR, BlurProps.decodeMaterial(99));
        assertEquals(16.0f, BlurProps.blurRadiusDp(99, 1.0f), 1e-4f);
    }

    @Test
    void intensityAndCornerRadiusSanitizationMatchRustSpec() {
        assertEquals(0.0f, BlurProps.sanitizeIntensity(-1.0f), 1e-4f);
        assertEquals(0.5f, BlurProps.sanitizeIntensity(0.5f), 1e-4f);
        assertEquals(1.0f, BlurProps.sanitizeIntensity(3.0f), 1e-4f);
        assertEquals(1.0f, BlurProps.sanitizeIntensity(Float.NaN), 1e-4f);
        assertEquals(1.0f, BlurProps.sanitizeIntensity(Float.POSITIVE_INFINITY), 1e-4f);
        assertEquals(1.0f, BlurProps.sanitizeIntensity(Float.NEGATIVE_INFINITY), 1e-4f);

        assertEquals(12.0f, BlurProps.blurRadiusDp(BlurMaterial.THICK, 0.5f), 1e-4f);
        assertEquals(0.0f, BlurProps.blurRadiusDp(BlurMaterial.REGULAR, 0.0f), 1e-4f);

        assertEquals(12.0f, BlurProps.clampCornerRadius(12.0f, 100.0f, 40.0f), 1e-4f);
        assertEquals(20.0f, BlurProps.clampCornerRadius(30.0f, 100.0f, 40.0f), 1e-4f);
        assertEquals(0.0f, BlurProps.clampCornerRadius(-4.0f, 100.0f, 40.0f), 1e-4f);
        assertEquals(0.0f, BlurProps.clampCornerRadius(Float.NaN, 100.0f, 40.0f), 1e-4f);
        assertEquals(0.0f, BlurProps.clampCornerRadius(8.0f, 0.0f, 40.0f), 1e-4f);
    }

    @Test
    void zeroAlphaTintTreatedAsAbsentAndVisibilityGatesEffect() {
        final int zeroAlpha = BlurProps.packRgba(255, 255, 255, 0);
        final BlurProps p1 = new BlurProps(BlurMaterial.REGULAR, 0.0f, true, zeroAlpha, 8.0f, false, 1.0f, true);
        assertEquals(0, p1.effectiveTintRgba());
        assertFalse(p1.hasEffect());

        final int visibleTint = BlurProps.packRgba(20, 60, 120, 128);
        final BlurProps p2 = new BlurProps(BlurMaterial.REGULAR, 0.0f, true, visibleTint, 8.0f, false, 1.0f, true);
        assertEquals(visibleTint, p2.effectiveTintRgba());
        assertTrue(p2.hasEffect());

        final BlurProps hidden = new BlurProps(BlurMaterial.THICK, 1.0f, true, visibleTint, 8.0f, true, 1.0f, false);
        assertFalse(hidden.hasEffect());
    }
}
