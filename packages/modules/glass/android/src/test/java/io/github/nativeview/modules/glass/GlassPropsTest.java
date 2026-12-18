package io.github.nativeview.modules.glass;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

import io.github.nativeview.modules.glass.generated.NvGlassPolicy;
import io.github.nativeview.modules.glass.generated.NvGlassTables;

public final class GlassPropsTest {
    @Test
    public void sanitizesVariantsAndSpacing() {
        assertEquals(NvGlassTables.Values.GlassVariant.REGULAR, GlassProps.sanitizeVariant(0));
        assertEquals(NvGlassTables.Values.GlassVariant.CLEAR, GlassProps.sanitizeVariant(1));
        assertEquals(NvGlassTables.Values.GlassVariant.TINTED, GlassProps.sanitizeVariant(2));
        assertEquals(NvGlassTables.Values.GlassVariant.CONTAINER, GlassProps.sanitizeVariant(3));
        assertEquals(NvGlassTables.Values.GlassVariant.REGULAR, GlassProps.sanitizeVariant(99));

        assertEquals(NvGlassPolicy.GLASS_DEFAULT_MERGE_SPACING_PX, GlassProps.sanitizeSpacing(-5f), 0.001f);
        assertEquals(NvGlassPolicy.GLASS_MAX_MERGE_SPACING_PX, GlassProps.sanitizeSpacing(500f), 0.001f);
    }

    @Test
    public void resolvesOpticsByVariantAndInteractiveFlag() {
        final GlassProps clear = new GlassProps(
                NvGlassTables.Values.GlassVariant.CLEAR,
                0, false, 0, -1f, -1f, 16f, 0, -1f, false, 1f, true);
        final GlassProps interactive = new GlassProps(
                NvGlassTables.Values.GlassVariant.REGULAR,
                NvGlassPolicy.GLASS_FLAG_INTERACTIVE | NvGlassPolicy.GLASS_FLAG_CONTINUOUS_CORNERS,
                true, 0x40FF8844, -1f, -1f, 20f, 1, 28f, false, 1f, true);
        final GlassProps container = new GlassProps(
                NvGlassTables.Values.GlassVariant.CONTAINER,
                0, false, 0, -1f, -1f, 0f, 1, 24f, false, 1f, true);

        assertTrue(clear.blurSigmaDp() < interactive.blurSigmaDp());
        assertTrue(interactive.isInteractive());
        assertTrue(interactive.continuousCorners);
        assertTrue(interactive.resolvedSpecular() > 0.85f);
        assertTrue(container.isContainer());
        assertFalse(container.hasEffect());
    }
}
