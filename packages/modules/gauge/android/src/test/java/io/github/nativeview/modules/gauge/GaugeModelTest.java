package io.github.nativeview.modules.gauge;

import static org.junit.jupiter.api.Assertions.*;

import io.github.nativeview.host.PackedSceneBuilder;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.modules.gauge.generated.NvGaugeTables;
import org.junit.jupiter.api.Test;

final class GaugeModelTest {

    @Test
    void normalizeMatchesRustParityAcrossEdgeCases() {
        assertEquals(0.5f, GaugeModel.normalize(50f, 0f, 100f));
        assertEquals(0.0f, GaugeModel.normalize(-10f, 0f, 100f));
        assertEquals(1.0f, GaugeModel.normalize(150f, 0f, 100f));
        assertEquals(0.5f, GaugeModel.normalize(0f, -50f, 50f));

        // Degenerate ranges & non-finite values always clamp to +0.0f.
        assertEquals(0.0f, GaugeModel.normalize(5f, 10f, 10f));
        assertEquals(0.0f, GaugeModel.normalize(5f, 20f, 10f));
        assertEquals(0.0f, GaugeModel.normalize(Float.NaN, 0f, 1f));
        assertEquals(0.0f, GaugeModel.normalize(0.5f, Float.NaN, 1f));
        assertEquals(0.0f, GaugeModel.normalize(0.5f, 0f, Float.NaN));
        assertEquals(0.0f, GaugeModel.normalize(Float.POSITIVE_INFINITY, 0f, 1f));
        assertEquals(0.0f, GaugeModel.normalize(Float.NEGATIVE_INFINITY, 0f, 1f));
        assertEquals(0.0f, GaugeModel.normalize(0.5f, Float.NEGATIVE_INFINITY, 1f));
        assertEquals(0.0f, GaugeModel.normalize(0.5f, 0f, Float.POSITIVE_INFINITY));

        // Extreme finite span must not overflow in f64.
        assertEquals(0.5f, GaugeModel.normalize(0f, -Float.MAX_VALUE, Float.MAX_VALUE), 1e-6f);

        // -0.0f must canonicalize to +0.0f (positive sign bit).
        final float nz = GaugeModel.normalize(-0.0f, 0f, 1f);
        assertEquals(0.0f, nz);
        assertEquals(0, Float.floatToRawIntBits(nz));

        // Subnormal inputs stay finite and accurate.
        final float subMax = Float.MIN_NORMAL * 0.5f;
        final float subVal = subMax * 0.5f;
        assertEquals(0.5f, GaugeModel.normalize(subVal, 0f, subMax), 1e-6f);
    }

    @Test
    void decodesGaugeRowFromSceneReader() {
        final int tint = 52 | (199 << 8) | (89 << 16) | (255 << 24);
        final PackedSceneBuilder builder = new PackedSceneBuilder(4, 1L, 1);
        builder.node(2, 1, 0f, 0f, 100f, 32f);
        final PackedTable t = builder.table(NvGaugeTables.Gauge.KEY, 0, NvGaugeTables.Gauge.WORDS, false);
        t.set(2, NvGaugeTables.Gauge.VALUE, 72f);
        t.set(2, NvGaugeTables.Gauge.MIN, 0f);
        t.set(2, NvGaugeTables.Gauge.MAX, 100f);
        t.set(2, NvGaugeTables.Gauge.STYLE, NvGaugeTables.Values.GaugeStyle.LINEAR_CAPACITY);
        t.set(2, NvGaugeTables.Gauge.LABEL, "Battery");
        t.set(2, NvGaugeTables.Gauge.VALUE_TEXT, "72%");
        t.set(2, NvGaugeTables.Gauge.TINT, tint);

        final SceneReader reader = new SceneReader().attach(builder.header(), builder.slabs());
        final GaugeModel model = GaugeModel.decode(reader, 2);
        assertNotNull(model);
        assertEquals(72f, model.value());
        assertEquals(0f, model.min());
        assertEquals(100f, model.max());
        assertEquals(GaugeModel.Style.LINEAR_CAPACITY, model.style());
        assertTrue(model.style().isLinear());
        assertTrue(model.style().isCapacity());
        assertEquals("Battery", model.label());
        assertEquals("72%", model.valueText());
        assertTrue(model.hasTint());
        assertEquals(tint, model.tintRgba());
        assertEquals(0.72f, model.normalizedFraction(), 1e-6f);
        assertEquals(720, model.scaledProgress(GaugeRemoteViews.PROGRESS_MAX));

        assertNull(GaugeModel.decode(reader, 1));
    }

    @Test
    void rejectsTruncatedTableWordsWithoutThrowing() {
        for (int words : new int[] {1, NvGaugeTables.Gauge.WORDS - 1}) {
            final PackedSceneBuilder builder = new PackedSceneBuilder(4, 1L, 1);
            builder.node(2, 1, 0f, 0f, 100f, 32f);
            final PackedTable shortTable = builder.table(NvGaugeTables.Gauge.KEY, 0, words, false);
            shortTable.row(2);

            final SceneReader reader = new SceneReader().attach(builder.header(), builder.slabs());
            assertNull(GaugeModel.decode(reader, 2));
        }
    }
}
