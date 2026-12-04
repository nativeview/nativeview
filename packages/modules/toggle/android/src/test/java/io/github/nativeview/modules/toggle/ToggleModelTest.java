package io.github.nativeview.modules.toggle;

import static org.junit.jupiter.api.Assertions.*;

import io.github.nativeview.host.PackedSceneBuilder;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.modules.toggle.generated.NvToggleTables;
import org.junit.jupiter.api.Test;

final class ToggleModelTest {

    @Test
    void decodesToggleRowAndTargetPolarityFromSceneReader() {
        final int tint = 52 | (199 << 8) | (89 << 16) | (255 << 24);
        final PackedSceneBuilder builder = new PackedSceneBuilder(4, 1L, 1);
        builder.node(2, 1, 0f, 0f, 120f, 40f);
        builder.node(3, 1, 0f, 40f, 120f, 40f);
        final PackedTable t = builder.table(NvToggleTables.Toggle.KEY, 0, NvToggleTables.Toggle.WORDS, false);
        t.set(2, NvToggleTables.Toggle.CHECKED, true);
        t.set(2, NvToggleTables.Toggle.DISABLED, false);
        t.set(2, NvToggleTables.Toggle.LABEL, "Airplane Mode");
        t.set(2, NvToggleTables.Toggle.TINT, tint);
        // Node 3 uses defaults (unchecked, enabled, empty label, no tint).
        t.row(3);

        final SceneReader reader = new SceneReader().attach(builder.header(), builder.slabs());

        final ToggleModel m2 = ToggleModel.decode(reader, 2);
        assertNotNull(m2);
        assertTrue(m2.checked());
        assertFalse(m2.disabled());
        assertEquals("Airplane Mode", m2.label());
        assertTrue(m2.hasTint());
        assertEquals(tint, m2.tintRgba());
        assertFalse(m2.toggledTargetValue());

        final ToggleModel m3 = ToggleModel.decode(reader, 3);
        assertNotNull(m3);
        assertFalse(m3.checked());
        assertFalse(m3.disabled());
        assertEquals("", m3.label());
        assertFalse(m3.hasTint());
        assertTrue(m3.toggledTargetValue());

        assertNull(ToggleModel.decode(reader, 1));
    }

    @Test
    void rejectsTruncatedTableWordsWithoutThrowing() {
        for (int words : new int[] {1, NvToggleTables.Toggle.WORDS - 1}) {
            final PackedSceneBuilder builder = new PackedSceneBuilder(4, 1L, 1);
            builder.node(2, 1, 0f, 0f, 120f, 40f);
            final PackedTable shortTable = builder.table(NvToggleTables.Toggle.KEY, 0, words, false);
            shortTable.row(2);

            final SceneReader reader = new SceneReader().attach(builder.header(), builder.slabs());
            assertNull(ToggleModel.decode(reader, 2));
        }
    }
}
