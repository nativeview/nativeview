package io.github.nativeview.modules.adaptivepaint;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;

import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.AdaptivePaint;
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SemanticTone;
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SystemColor;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import org.junit.jupiter.api.Test;

final class AdaptivePaintResolverTest {
    /** NativeView packed {@code RGBA8888}: {@code r | g << 8 | b << 16 | a << 24}. */
    private static int rgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    private static TableReader attachRows(int[]... rows) {
        final ByteBuffer buf =
                ByteBuffer.allocateDirect(rows.length * AdaptivePaint.WORDS * 4)
                        .order(ByteOrder.LITTLE_ENDIAN);
        for (int[] row : rows) {
            for (int w = 0; w < AdaptivePaint.WORDS; w++) {
                buf.putInt(row[w]);
            }
        }
        buf.flip();
        return new TableReader()
                .attach(
                        AdaptivePaint.KEY,
                        0,
                        AdaptivePaint.WORDS,
                        rows.length,
                        buf,
                        null,
                        null,
                        0,
                        null,
                        0,
                        null,
                        0,
                        null,
                        0);
    }

    @Test
    void generatedTableMetadataMatchesFourWordSparseSchema() {
        assertEquals(4, AdaptivePaint.WORDS);
        assertFalse(AdaptivePaint.DENSE);
        assertEquals(16, SystemColor.INFO);

        final int slate50 = rgba(248, 250, 252, 255);
        assertEquals(248, Rgba.r(slate50));
        assertEquals(250, Rgba.g(slate50));
        assertEquals(252, Rgba.b(slate50));
        assertEquals(255, Rgba.a(slate50));
    }

    @Test
    void packRowMatchesFieldSpecBitPositionsAndToneAccessors() {
        final int darkBg = rgba(15, 23, 42, 255);
        final int darkFg = rgba(248, 250, 252, 255);
        final int darkBorder = rgba(63, 63, 70, 255);

        final int[] row = AdaptivePaintResolver.packRow(
                SystemColor.SURFACE_ELEVATED,
                SystemColor.LABEL_PRIMARY,
                SystemColor.BORDER_STRONG,
                SemanticTone.EMPHASIS,
                SemanticTone.WARNING,
                darkBg,
                darkFg,
                darkBorder);

        assertEquals(AdaptivePaint.WORDS, row.length);
        assertEquals(SystemColor.SURFACE_ELEVATED, AdaptivePaint.BG_SYSTEM.extract(row[AdaptivePaint.BG_SYSTEM.word]));
        assertEquals(SystemColor.LABEL_PRIMARY, AdaptivePaint.FG_SYSTEM.extract(row[AdaptivePaint.FG_SYSTEM.word]));
        assertEquals(SystemColor.BORDER_STRONG, AdaptivePaint.BORDER_SYSTEM.extract(row[AdaptivePaint.BORDER_SYSTEM.word]));
        assertEquals(SemanticTone.EMPHASIS, AdaptivePaint.BG_TONE.extract(row[AdaptivePaint.BG_TONE.word]));
        assertEquals(SemanticTone.WARNING, AdaptivePaint.FG_TONE.extract(row[AdaptivePaint.FG_TONE.word]));
        assertEquals(1, AdaptivePaint.DARK_BG.extract(row[AdaptivePaint.DARK_BG.word]));
        assertEquals(1, AdaptivePaint.DARK_FG.extract(row[AdaptivePaint.DARK_FG.word]));
        assertEquals(1, AdaptivePaint.DARK_BORDER.extract(row[AdaptivePaint.DARK_BORDER.word]));
        assertEquals(darkBg, row[AdaptivePaint.DARK_BG.valWord]);
        assertEquals(darkFg, row[AdaptivePaint.DARK_FG.valWord]);
        assertEquals(darkBorder, row[AdaptivePaint.DARK_BORDER.valWord]);

        assertEquals(SemanticTone.EMPHASIS, AdaptivePaintResolver.bgTone(row));
        assertEquals(SemanticTone.WARNING, AdaptivePaintResolver.fgTone(row));

        final int[] noDark = AdaptivePaintResolver.packRow(
                SystemColor.NONE,
                SystemColor.NONE,
                SystemColor.NONE,
                SemanticTone.GOOD,
                SemanticTone.ATTENTION,
                null,
                null,
                null);
        assertEquals(0, AdaptivePaint.DARK_BG.extract(noDark[AdaptivePaint.DARK_BG.word]));
        assertEquals(0, AdaptivePaint.DARK_FG.extract(noDark[AdaptivePaint.DARK_FG.word]));
        assertEquals(0, AdaptivePaint.DARK_BORDER.extract(noDark[AdaptivePaint.DARK_BORDER.word]));
        assertEquals(SemanticTone.GOOD, AdaptivePaintResolver.bgTone(noDark));
        assertEquals(SemanticTone.ATTENTION, AdaptivePaintResolver.fgTone(noDark));
    }

    @Test
    void allChannelsFollowThreeTierPrecedenceInLightAndDarkModes() {
        final int bgLight = rgba(248, 250, 252, 255);
        final int bgDark = rgba(15, 23, 42, 255);
        final int bgSysLight = rgba(37, 99, 235, 255);
        final int bgSysDark = rgba(96, 165, 250, 255);

        final int fgLight = rgba(15, 23, 42, 255);
        final int fgDark = rgba(241, 245, 249, 255);
        final int fgSysLight = rgba(22, 163, 74, 255);
        final int fgSysDark = rgba(74, 222, 128, 255);

        final int borderLight = rgba(226, 232, 240, 255);
        final int borderDark = rgba(51, 65, 85, 255);
        final int borderSysLight = rgba(220, 38, 38, 255);
        final int borderSysDark = rgba(248, 113, 113, 255);

        final AdaptivePaintResolver.SystemColorLookup lookup = (role, dark) -> {
            if (role == SystemColor.ACCENT) return dark ? bgSysDark : bgSysLight;
            if (role == SystemColor.SUCCESS) return dark ? fgSysDark : fgSysLight;
            if (role == SystemColor.DANGER) return dark ? borderSysDark : borderSysLight;
            return null;
        };

        // Tier 1: SystemColor takes precedence over explicit dark pair and light fallback on all 3 channels.
        final int[] tier1 = AdaptivePaintResolver.packRow(
                SystemColor.ACCENT, SystemColor.SUCCESS, SystemColor.DANGER,
                SemanticTone.ACCENT, SemanticTone.GOOD,
                bgDark, fgDark, borderDark);
        assertEquals(bgSysLight, AdaptivePaintResolver.resolveBackground(tier1, bgLight, false, lookup));
        assertEquals(bgSysDark, AdaptivePaintResolver.resolveBackground(tier1, bgLight, true, lookup));
        assertEquals(fgSysLight, AdaptivePaintResolver.resolveForeground(tier1, fgLight, false, lookup));
        assertEquals(fgSysDark, AdaptivePaintResolver.resolveForeground(tier1, fgLight, true, lookup));
        assertEquals(borderSysLight, AdaptivePaintResolver.resolveBorder(tier1, borderLight, false, lookup));
        assertEquals(borderSysDark, AdaptivePaintResolver.resolveBorder(tier1, borderLight, true, lookup));

        // Tier 2: Explicit dark override used in dark mode, light fallback in light mode.
        final int transparentBlack = rgba(0, 0, 0, 0);
        final int[] tier2 = AdaptivePaintResolver.packRow(
                SystemColor.NONE, SystemColor.NONE, SystemColor.NONE,
                SemanticTone.ATTENTION, SemanticTone.DEFAULT,
                bgDark, transparentBlack, borderDark);
        assertEquals(bgLight, AdaptivePaintResolver.resolveBackground(tier2, bgLight, false, lookup));
        assertEquals(bgDark, AdaptivePaintResolver.resolveBackground(tier2, bgLight, true, lookup));
        // Explicit transparent black (0x00000000) preserves presence bit in dark mode.
        assertEquals(fgLight, AdaptivePaintResolver.resolveForeground(tier2, fgLight, false, lookup));
        assertEquals(transparentBlack, AdaptivePaintResolver.resolveForeground(tier2, fgLight, true, lookup));
        assertEquals(borderLight, AdaptivePaintResolver.resolveBorder(tier2, borderLight, false, lookup));
        assertEquals(borderDark, AdaptivePaintResolver.resolveBorder(tier2, borderLight, true, lookup));

        // Tier 3: Fixed RGBA ignores dark mode when dark override is absent and role is NONE.
        final int[] tier3 = AdaptivePaintResolver.packRow(
                SystemColor.NONE, SystemColor.NONE, SystemColor.NONE,
                SemanticTone.DEFAULT, SemanticTone.DEFAULT,
                null, null, null);
        assertEquals(bgLight, AdaptivePaintResolver.resolveBackground(tier3, bgLight, false, lookup));
        assertEquals(bgLight, AdaptivePaintResolver.resolveBackground(tier3, bgLight, true, lookup));
        assertEquals(fgLight, AdaptivePaintResolver.resolveForeground(tier3, fgLight, false, lookup));
        assertEquals(fgLight, AdaptivePaintResolver.resolveForeground(tier3, fgLight, true, lookup));
        assertEquals(borderLight, AdaptivePaintResolver.resolveBorder(tier3, borderLight, false, lookup));
        assertEquals(borderLight, AdaptivePaintResolver.resolveBorder(tier3, borderLight, true, lookup));
    }

    @Test
    void tier1FallsThroughToTier2AndTier3WhenLookupReturnsNullOrIsNull() {
        final int light = rgba(255, 255, 255, 255);
        final int dark = rgba(24, 24, 27, 255);
        final AdaptivePaintResolver.SystemColorLookup alwaysNullLookup = (role, darkMode) -> null;

        // Non-NONE system role with dark pair present -> falls through to Tier 2 (dark in dark mode, light in light mode).
        final int[] withDark = AdaptivePaintResolver.packRow(
                SystemColor.INFO, SystemColor.WARNING, SystemColor.BORDER_SUBTLE,
                SemanticTone.DEFAULT, SemanticTone.DEFAULT,
                dark, dark, dark);
        assertEquals(light, AdaptivePaintResolver.resolveBackground(withDark, light, false, alwaysNullLookup));
        assertEquals(dark, AdaptivePaintResolver.resolveBackground(withDark, light, true, alwaysNullLookup));
        assertEquals(light, AdaptivePaintResolver.resolveForeground(withDark, light, false, alwaysNullLookup));
        assertEquals(dark, AdaptivePaintResolver.resolveForeground(withDark, light, true, alwaysNullLookup));
        assertEquals(light, AdaptivePaintResolver.resolveBorder(withDark, light, false, alwaysNullLookup));
        assertEquals(dark, AdaptivePaintResolver.resolveBorder(withDark, light, true, alwaysNullLookup));

        // Same fallthrough when lookup itself is null.
        assertEquals(light, AdaptivePaintResolver.resolveBackground(withDark, light, false, null));
        assertEquals(dark, AdaptivePaintResolver.resolveBackground(withDark, light, true, null));
        assertEquals(light, AdaptivePaintResolver.resolveForeground(withDark, light, false, null));
        assertEquals(dark, AdaptivePaintResolver.resolveForeground(withDark, light, true, null));
        assertEquals(light, AdaptivePaintResolver.resolveBorder(withDark, light, false, null));
        assertEquals(dark, AdaptivePaintResolver.resolveBorder(withDark, light, true, null));

        // Non-NONE system role without dark pair -> falls through to Tier 3 (light fallback in both modes).
        final int[] withoutDark = AdaptivePaintResolver.packRow(
                SystemColor.INFO, SystemColor.WARNING, SystemColor.BORDER_SUBTLE,
                SemanticTone.DEFAULT, SemanticTone.DEFAULT,
                null, null, null);
        assertEquals(light, AdaptivePaintResolver.resolveBackground(withoutDark, light, true, alwaysNullLookup));
        assertEquals(light, AdaptivePaintResolver.resolveForeground(withoutDark, light, true, null));
        assertEquals(light, AdaptivePaintResolver.resolveBorder(withoutDark, light, true, alwaysNullLookup));

        // Direct resolveChannel primitive and boxed overloads agree, and hasDark=false ignores darkRgba.
        assertEquals(light, AdaptivePaintResolver.resolveChannel(SystemColor.INFO, light, false, dark, true, alwaysNullLookup));
        assertEquals(dark, AdaptivePaintResolver.resolveChannel(SystemColor.INFO, light, true, dark, true, null));
        assertEquals(light, AdaptivePaintResolver.resolveChannel(SystemColor.INFO, light, (Integer) null, true, alwaysNullLookup));
        assertEquals(dark, AdaptivePaintResolver.resolveChannel(SystemColor.INFO, light, Integer.valueOf(dark), true, null));
    }

    @Test
    void tableReaderZeroCopyOverloadsMatchArrayOverloads() {
        final int bgLight = rgba(255, 255, 255, 255);
        final int bgDark = rgba(24, 24, 27, 255);
        final int fgLight = rgba(15, 23, 42, 255);
        final int fgDark = rgba(248, 250, 252, 255);
        final int borderLight = rgba(203, 213, 225, 255);
        final int borderDark = rgba(71, 85, 105, 255);
        final int sysAccentLight = rgba(37, 99, 235, 255);
        final int sysAccentDark = rgba(96, 165, 250, 255);

        final AdaptivePaintResolver.SystemColorLookup lookup = (role, dark) -> {
            if (role == SystemColor.ACCENT) return dark ? sysAccentDark : sysAccentLight;
            return null;
        };

        final int[] row0 = AdaptivePaintResolver.packRow(
                SystemColor.ACCENT, SystemColor.NONE, SystemColor.INFO,
                SemanticTone.EMPHASIS, SemanticTone.ACCENT,
                bgDark, fgDark, borderDark);
        final int[] row1 = AdaptivePaintResolver.packRow(
                SystemColor.NONE, SystemColor.NONE, SystemColor.NONE,
                SemanticTone.WARNING, SemanticTone.GOOD,
                null, rgba(0, 0, 0, 0), null);

        final TableReader reader = attachRows(row0, row1);

        // Row 0: bg=Tier 1 (system), fg=Tier 2 (dark pair), border=Tier 1->2 fallthrough (INFO unhandled).
        assertEquals(SemanticTone.EMPHASIS, AdaptivePaintResolver.bgTone(reader, 0));
        assertEquals(SemanticTone.ACCENT, AdaptivePaintResolver.fgTone(reader, 0));
        assertEquals(sysAccentLight, AdaptivePaintResolver.resolveBackground(reader, 0, bgLight, false, lookup));
        assertEquals(sysAccentDark, AdaptivePaintResolver.resolveBackground(reader, 0, bgLight, true, lookup));
        assertEquals(fgLight, AdaptivePaintResolver.resolveForeground(reader, 0, fgLight, false, lookup));
        assertEquals(fgDark, AdaptivePaintResolver.resolveForeground(reader, 0, fgLight, true, lookup));
        assertEquals(borderLight, AdaptivePaintResolver.resolveBorder(reader, 0, borderLight, false, lookup));
        assertEquals(borderDark, AdaptivePaintResolver.resolveBorder(reader, 0, borderLight, true, lookup));

        // Row 1: bg=Tier 3 (fixed), fg=Tier 2 (transparent black), border=Tier 3 (fixed).
        assertEquals(SemanticTone.WARNING, AdaptivePaintResolver.bgTone(reader, 1));
        assertEquals(SemanticTone.GOOD, AdaptivePaintResolver.fgTone(reader, 1));
        assertEquals(bgLight, AdaptivePaintResolver.resolveBackground(reader, 1, bgLight, false, lookup));
        assertEquals(bgLight, AdaptivePaintResolver.resolveBackground(reader, 1, bgLight, true, lookup));
        assertEquals(fgLight, AdaptivePaintResolver.resolveForeground(reader, 1, fgLight, false, lookup));
        assertEquals(rgba(0, 0, 0, 0), AdaptivePaintResolver.resolveForeground(reader, 1, fgLight, true, lookup));
        assertEquals(borderLight, AdaptivePaintResolver.resolveBorder(reader, 1, borderLight, false, lookup));
        assertEquals(borderLight, AdaptivePaintResolver.resolveBorder(reader, 1, borderLight, true, lookup));
    }

    @Test
    void validatesNullAndShortRowWordsAndNullTableReader() {
        assertThrows(NullPointerException.class, () -> AdaptivePaintResolver.bgTone((int[]) null));
        assertThrows(NullPointerException.class, () -> AdaptivePaintResolver.fgTone((int[]) null));
        assertThrows(
                NullPointerException.class,
                () -> AdaptivePaintResolver.resolveBackground((int[]) null, 0, false, null));
        assertThrows(
                NullPointerException.class,
                () -> AdaptivePaintResolver.resolveForeground((int[]) null, 0, false, null));
        assertThrows(
                NullPointerException.class,
                () -> AdaptivePaintResolver.resolveBorder((int[]) null, 0, false, null));

        for (int len : new int[] {0, 1, AdaptivePaint.WORDS - 1}) {
            final int[] shortRow = new int[len];
            assertThrows(IllegalArgumentException.class, () -> AdaptivePaintResolver.bgTone(shortRow));
            assertThrows(IllegalArgumentException.class, () -> AdaptivePaintResolver.fgTone(shortRow));
            assertThrows(
                    IllegalArgumentException.class,
                    () -> AdaptivePaintResolver.resolveBackground(shortRow, 0, false, null));
            assertThrows(
                    IllegalArgumentException.class,
                    () -> AdaptivePaintResolver.resolveForeground(shortRow, 0, false, null));
            assertThrows(
                    IllegalArgumentException.class,
                    () -> AdaptivePaintResolver.resolveBorder(shortRow, 0, false, null));
        }

        assertThrows(NullPointerException.class, () -> AdaptivePaintResolver.bgTone(null, 0));
        assertThrows(NullPointerException.class, () -> AdaptivePaintResolver.fgTone(null, 0));
        assertThrows(
                NullPointerException.class,
                () -> AdaptivePaintResolver.resolveBackground((TableReader) null, 0, 0, false, null));
        assertThrows(
                NullPointerException.class,
                () -> AdaptivePaintResolver.resolveForeground((TableReader) null, 0, 0, false, null));
        assertThrows(
                NullPointerException.class,
                () -> AdaptivePaintResolver.resolveBorder((TableReader) null, 0, 0, false, null));

        final ByteBuffer dummyBuf = ByteBuffer.allocateDirect(16).order(ByteOrder.LITTLE_ENDIAN);
        final TableReader wrongKeyReader = new TableReader().attach(
                Key64.fromHalves(0x11111111, 0x22222222),
                0,
                AdaptivePaint.WORDS,
                1,
                dummyBuf,
                null,
                null,
                0,
                null,
                0,
                null,
                0,
                null,
                0);
        assertThrows(IllegalArgumentException.class, () -> AdaptivePaintResolver.bgTone(wrongKeyReader, 0));
        assertThrows(
                IllegalArgumentException.class,
                () -> AdaptivePaintResolver.resolveBackground(wrongKeyReader, 0, 0, true, null));

        final TableReader shortWordsReader = new TableReader().attach(
                AdaptivePaint.KEY,
                0,
                2,
                1,
                dummyBuf,
                null,
                null,
                0,
                null,
                0,
                null,
                0,
                null,
                0);
        assertThrows(IllegalArgumentException.class, () -> AdaptivePaintResolver.fgTone(shortWordsReader, 0));
        assertThrows(
                IllegalArgumentException.class,
                () -> AdaptivePaintResolver.resolveBorder(shortWordsReader, 0, 0, true, null));
    }
}
