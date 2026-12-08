package io.github.nativeview.modules.adaptivepaint;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;

import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.AdaptivePaint;
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SemanticTone;
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SystemColor;
import org.junit.jupiter.api.Test;

final class AdaptivePaintResolverTest {
    @Test
    void generatedTableMetadataMatchesFourWordSparseSchema() {
        assertEquals(4, AdaptivePaint.WORDS);
        assertFalse(AdaptivePaint.DENSE);
        assertEquals(16, SystemColor.INFO);
    }

    @Test
    void threeTierPrecedenceAndTransparentBlackPresenceBit() {
        final int light = 0xFFF8FAFC;
        final int darkPair = 0xFF0F172A;
        final int sysLight = 0xFF2563EB;
        final int sysDark = 0xFF60A5FA;

        final AdaptivePaintResolver.SystemColorLookup lookup = (role, dark) -> {
            if (role == SystemColor.ACCENT) return dark ? sysDark : sysLight;
            return null;
        };

        // Tier 1: SystemColor takes precedence over explicit dark pair and light fallback.
        final int[] tier1 = AdaptivePaintResolver.packRow(
                SystemColor.ACCENT, SystemColor.NONE, SystemColor.NONE,
                SemanticTone.ACCENT, SemanticTone.DEFAULT,
                darkPair, null, null);
        assertEquals(sysLight, AdaptivePaintResolver.resolveBackground(tier1, light, false, lookup));
        assertEquals(sysDark, AdaptivePaintResolver.resolveBackground(tier1, light, true, lookup));

        // Tier 2: When OS lookup returns null or role is NONE, falls back to dark pair / light fallback.
        final int[] tier2 = AdaptivePaintResolver.packRow(
                SystemColor.NONE, SystemColor.NONE, SystemColor.NONE,
                SemanticTone.ATTENTION, SemanticTone.DEFAULT,
                darkPair, 0x00000000, null);
        assertEquals(light, AdaptivePaintResolver.resolveBackground(tier2, light, false, lookup));
        assertEquals(darkPair, AdaptivePaintResolver.resolveBackground(tier2, light, true, lookup));
        // Explicit transparent black (0x00000000) preserves presence bit in dark mode.
        assertEquals(0x00000000, AdaptivePaintResolver.resolveForeground(tier2, 0xFF111111, true, lookup));

        // Tier 3: Fixed RGBA ignores dark mode when dark override is absent and role is NONE.
        final int[] tier3 = AdaptivePaintResolver.packRow(
                SystemColor.NONE, SystemColor.NONE, SystemColor.NONE,
                SemanticTone.DEFAULT, SemanticTone.DEFAULT,
                null, null, null);
        assertEquals(0xFF334155, AdaptivePaintResolver.resolveBorder(tier3, 0xFF334155, false, lookup));
        assertEquals(0xFF334155, AdaptivePaintResolver.resolveBorder(tier3, 0xFF334155, true, lookup));
    }
}
