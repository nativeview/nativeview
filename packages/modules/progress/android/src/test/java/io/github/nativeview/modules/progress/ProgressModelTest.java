package io.github.nativeview.modules.progress;

import static org.junit.jupiter.api.Assertions.*;

import io.github.nativeview.host.PackedSceneBuilder;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.modules.progress.generated.NvProgressTables;
import org.junit.jupiter.api.Test;

final class ProgressModelTest {

    @Test
    void computeFractionMatchesRustParityAcrossEdgeCases() {
        // Indeterminate always wins.
        assertNull(ProgressModel.computeFraction(50f, 100f, true, false, 100, 200, 150));
        assertNull(ProgressModel.computeFraction(50f, 100f, true, true, 100, 200, 150));

        // Determinate clamping & degenerate guards.
        assertEquals(0.25f, ProgressModel.computeFraction(25f, 100f, false, false, 0, 0, 0));
        assertEquals(0.0f, ProgressModel.computeFraction(-5f, 100f, false, false, 0, 0, 0));
        assertEquals(1.0f, ProgressModel.computeFraction(250f, 100f, false, false, 0, 0, 0));
        assertEquals(0.0f, ProgressModel.computeFraction(Float.NaN, 100f, false, false, 0, 0, 0));
        assertEquals(0.0f, ProgressModel.computeFraction(10f, 0f, false, false, 0, 0, 0));
        assertEquals(0.0f, ProgressModel.computeFraction(10f, -4f, false, false, 0, 0, 0));
        assertEquals(0.0f, ProgressModel.computeFraction(10f, Float.POSITIVE_INFINITY, false, false, 0, 0, 0));
        assertEquals(0.0f, ProgressModel.computeFraction(10f, Float.NEGATIVE_INFINITY, false, false, 0, 0, 0));

        // Degenerate determinate bounds stay 0.0 even with countsDown = true.
        assertEquals(0.0f, ProgressModel.computeFraction(10f, 0f, false, true, 0, 0, 0));
        assertEquals(0.0f, ProgressModel.computeFraction(10f, -4f, false, true, 0, 0, 0));
        assertEquals(0.0f, ProgressModel.computeFraction(Float.NaN, 100f, false, true, 0, 0, 0));

        // -0.0f canonicalizes to +0.0f.
        final Float nz = ProgressModel.computeFraction(-0.0f, 100f, false, false, 0, 0, 0);
        assertNotNull(nz);
        assertEquals(0, Float.floatToRawIntBits(nz));

        // countsDown inverts valid determinate & timer fractions.
        assertEquals(0.75f, ProgressModel.computeFraction(25f, 100f, false, true, 0, 0, 0));
        assertEquals(1.0f, ProgressModel.computeFraction(0f, 100f, false, true, 0, 0, 0));
        assertEquals(0.0f, ProgressModel.computeFraction(100f, 100f, false, true, 0, 0, 0));

        // Timer interval clamping & inverted timer fallback (timerEnd <= timerStart falls back to determinate).
        assertEquals(0.0f, ProgressModel.computeFraction(0f, 1f, false, false, 1000, 1100, 900));
        assertEquals(0.25f, ProgressModel.computeFraction(0f, 1f, false, false, 1000, 1100, 1025));
        assertEquals(1.0f, ProgressModel.computeFraction(0f, 1f, false, false, 1000, 1100, 1200));
        assertEquals(1.0f, ProgressModel.computeFraction(0f, 1f, false, true, 1000, 1100, 900));
        assertEquals(0.75f, ProgressModel.computeFraction(0f, 1f, false, true, 1000, 1100, 1025));
        assertEquals(0.0f, ProgressModel.computeFraction(0f, 1f, false, true, 1000, 1100, 1200));
        assertEquals(0.4f, ProgressModel.computeFraction(4f, 10f, false, false, 2000, 1000, 1500), 1e-6f);

        // Extreme i64 range does not overflow.
        final Float mid = ProgressModel.computeFraction(0f, 1f, false, false, Long.MIN_VALUE, Long.MAX_VALUE, 0L);
        assertNotNull(mid);
        assertEquals(0.5f, mid, 1e-6f);

        // Primitive zero-boxing computeFractionOrNaN parity.
        assertTrue(Float.isNaN(ProgressModel.computeFractionOrNaN(50f, 100f, true, false, 100, 200, 150)));
        assertEquals(0.25f, ProgressModel.computeFractionOrNaN(25f, 100f, false, false, 0, 0, 0), 1e-6f);
        assertEquals(0.75f, ProgressModel.computeFractionOrNaN(25f, 100f, false, true, 0, 0, 0), 1e-6f);
        assertEquals(0.5f, ProgressModel.computeFractionOrNaN(0f, 1f, false, false, Long.MIN_VALUE, Long.MAX_VALUE, 0L), 1e-6f);
    }

    @Test
    void decodesProgressRowFromSceneReader() {
        final int tint = 0 | (122 << 8) | (255 << 16) | (255 << 24);
        final PackedSceneBuilder builder = new PackedSceneBuilder(4, 1L, 1);
        builder.node(2, 1, 0f, 0f, 120f, 12f);
        final PackedTable t = builder.table(NvProgressTables.Progress.KEY, 0, NvProgressTables.Progress.WORDS, false);
        t.set(2, NvProgressTables.Progress.VALUE, 0f);
        t.set(2, NvProgressTables.Progress.TOTAL, 1f);
        t.set(2, NvProgressTables.Progress.INDETERMINATE, false);
        t.set(2, NvProgressTables.Progress.COUNTS_DOWN, true);
        t.set(2, NvProgressTables.Progress.TIMER_START_S, 1_700_000_000L);
        t.set(2, NvProgressTables.Progress.TIMER_END_S, 1_700_000_600L);
        t.set(2, NvProgressTables.Progress.TINT, tint);

        final SceneReader reader = new SceneReader().attach(builder.header(), builder.slabs());
        final ProgressModel model = ProgressModel.decode(reader, 2);
        assertNotNull(model);
        assertTrue(model.hasTimerInterval());
        assertTrue(model.countsDown());
        assertTrue(model.hasTint());
        assertEquals(tint, model.tintRgba());
        assertEquals(0.75f, model.fractionAt(1_700_000_150L), 1e-6f);
        assertEquals(750, model.scaledProgress(1_700_000_150L, ProgressRemoteViews.PROGRESS_MAX));

        assertNull(ProgressModel.decode(reader, 1));
    }

    @Test
    void rejectsTruncatedTableWordsWithoutThrowing() {
        for (int words : new int[] {1, NvProgressTables.Progress.WORDS - 1}) {
            final PackedSceneBuilder builder = new PackedSceneBuilder(4, 1L, 1);
            builder.node(2, 1, 0f, 0f, 120f, 12f);
            final PackedTable shortTable = builder.table(NvProgressTables.Progress.KEY, 0, words, false);
            shortTable.row(2);

            final SceneReader reader = new SceneReader().attach(builder.header(), builder.slabs());
            assertNull(ProgressModel.decode(reader, 2));
        }
    }
}
