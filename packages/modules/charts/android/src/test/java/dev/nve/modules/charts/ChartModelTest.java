package dev.nve.modules.charts;

import static org.junit.jupiter.api.Assertions.*;

import dev.nve.host.PackedSceneBuilder;
import dev.nve.host.PackedTable;
import dev.nve.host.SceneReader;
import dev.nve.host.Xxh64;
import dev.nve.host.generated.NveChartSpec;
import dev.nve.host.generated.NveModuleTables;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import org.junit.jupiter.api.Test;

final class ChartModelTest {
    private static int f(float v) {
        return Float.floatToRawIntBits(v);
    }

    private static void appendStr(List<Integer> out, String s) {
        final byte[] utf8 = s.getBytes(StandardCharsets.UTF_8);
        out.add(utf8.length);
        final int padded = ((utf8.length + 3) >> 2) * 4;
        for (int i = 0; i < padded; i += 4) {
            int w = 0;
            for (int b = 0; b < 4; b++) {
                if (i + b < utf8.length) w |= (utf8[i + b] & 0xFF) << (b * 8);
            }
            out.add(w);
        }
    }

    private static byte[] buildSpec(
            int kind, int flags, int yScale, int yFmt, int weighting, float yMin, float yMax, int opCount, List<Integer> ops) {
        final int totalWords = 10 + ops.size();
        final ByteBuffer buf = ByteBuffer.allocate(totalWords * 4).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(0, opCount);
        buf.putInt(12, kind);
        buf.putInt(16, flags);
        buf.putInt(20, yScale);
        buf.putInt(24, yFmt);
        buf.putInt(28, weighting);
        buf.putFloat(32, yMin);
        buf.putFloat(36, yMax);
        for (int i = 0; i < ops.size(); i++) {
            buf.putInt(40 + i * 4, ops.get(i));
        }
        final byte[] bytes = buf.array();
        final long hash = Xxh64.hash(bytes, 12, bytes.length - 12, 0L);
        buf.putInt(4, (int) hash);
        buf.putInt(8, (int) (hash >>> 32));
        return bytes;
    }

    private static byte[] encodePalette(ChartModel.Palette p) {
        final ByteBuffer buf = ByteBuffer.allocate(ChartModel.Palette.BYTE_COUNT).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(0, p.bg);
        buf.putInt(4, p.surface);
        buf.putInt(8, p.grid);
        buf.putInt(12, p.axis);
        buf.putInt(16, p.text);
        buf.putInt(20, p.textMuted);
        buf.putInt(24, p.focus);
        buf.putInt(28, p.threshold);
        buf.putInt(32, p.colorRgba(ChartModel.ColorSlot.SERIES0));
        buf.putInt(36, p.colorRgba(ChartModel.ColorSlot.SERIES1));
        buf.putInt(40, p.colorRgba(ChartModel.ColorSlot.SERIES2));
        buf.putInt(44, p.colorRgba(ChartModel.ColorSlot.SERIES3));
        buf.putInt(48, p.colorRgba(ChartModel.ColorSlot.SERIES4));
        buf.putInt(52, p.colorRgba(ChartModel.ColorSlot.SERIES5));
        return buf.array();
    }

    private static byte[] sampleLineSpec() {
        final List<Integer> ops = new ArrayList<>();
        int count = 0;
        ops.add(NveChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X_TITLE); ops.add(0); appendStr(ops, "Month"); count++;
        ops.add(NveChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_Y_TITLE); ops.add(0); appendStr(ops, "Score"); count++;
        final String[] months = {"Jan", "Feb", "Mar"};
        for (int i = 0; i < months.length; i++) {
            ops.add(NveChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(i); appendStr(ops, months[i]); count++;
        }
        ops.add(NveChartSpec.OP_SERIES_META); ops.add(0); ops.add(0); ops.add(ChartModel.SERIES_FLAG_AREA_FILL); appendStr(ops, "L2+"); count++;
        final float[] ys = {20f, 55f, 88f};
        for (int i = 0; i < ys.length; i++) {
            ops.add(NveChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(i)); ops.add(f(ys[i])); appendStr(ops, ""); count++;
        }
        ops.add(NveChartSpec.OP_REFERENCE_LINE); ops.add(ChartModel.AXIS_Y); ops.add(f(80f)); ops.add(ChartModel.ColorSlot.THRESHOLD.wireValue); ops.add(ChartModel.REF_LINE_FLAG_DASHED); appendStr(ops, "Target 80%"); count++;
        final int flags = ChartModel.FLAG_SHOW_GRID | ChartModel.FLAG_SHOW_AXES | ChartModel.FLAG_SHOW_LEGEND | ChartModel.FLAG_HAS_Y_MIN | ChartModel.FLAG_HAS_Y_MAX;
        return buildSpec(ChartModel.Kind.LINE.wireValue, flags, 0, ChartModel.AxisFormat.PERCENT.wireValue, 1, 0f, 100f, count, ops);
    }

    @Test
    void decodesAllSevenChartKindsAndComputesLayouts() {
        // Line
        final ChartModel.Spec line = ChartModel.Spec.decode(sampleLineSpec());
        assertNotNull(line);
        assertEquals(ChartModel.Kind.LINE, line.kind);
        assertEquals(ChartModel.AxisFormat.PERCENT, line.yFormat);
        assertEquals("Month", line.xTitle);
        assertEquals(List.of("Jan", "Feb", "Mar"), line.xLabels);
        assertEquals(1, line.series.size());
        assertTrue(line.series.get(0).areaFill);
        assertEquals(1, line.referenceLines.size());

        final ChartLayout.Axis axis = ChartLayout.computeValueAxis(line, 5);
        assertEquals(0f, axis.min, 1e-4f);
        assertEquals(100f, axis.max, 1e-4f);
        assertEquals("0%", axis.ticks.get(0).label);
        assertEquals("100%", axis.ticks.get(axis.ticks.size() - 1).label);

        // Bar, StackedBar, Area, Sparkline
        for (ChartModel.Kind kind : new ChartModel.Kind[] {ChartModel.Kind.BAR, ChartModel.Kind.STACKED_BAR, ChartModel.Kind.AREA, ChartModel.Kind.SPARKLINE}) {
            final List<Integer> ops = new ArrayList<>();
            ops.add(NveChartSpec.OP_SERIES_META); ops.add(0); ops.add(1); ops.add(0); appendStr(ops, "S0");
            ops.add(NveChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(0f)); ops.add(f(25f)); appendStr(ops, "A");
            ops.add(NveChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(1f)); ops.add(f(50f)); appendStr(ops, "B");
            final byte[] raw = buildSpec(kind.wireValue, ChartModel.FLAG_SHOW_AXES, 0, ChartModel.AxisFormat.NUMBER.wireValue, 1, 0f, 0f, 3, ops);
            final ChartModel.Spec decoded = ChartModel.Spec.decode(raw);
            assertNotNull(decoded);
            assertEquals(kind, decoded.kind);
            if (kind == ChartModel.Kind.BAR || kind == ChartModel.Kind.STACKED_BAR) {
                final ChartLayout.Rect plot = ChartLayout.computePlotRect(decoded, 400f, 200f);
                final List<ChartLayout.BarRect> bars = ChartLayout.computeBars(decoded, plot, ChartLayout.computeValueAxis(decoded, 4));
                assertEquals(2, bars.size());
            }
        }

        // Treemap
        final List<Integer> tmOps = new ArrayList<>();
        tmOps.add(NveChartSpec.OP_TREEMAP_GROUP); tmOps.add(0); tmOps.add(0); tmOps.add(0); appendStr(tmOps, "Core");
        tmOps.add(NveChartSpec.OP_TREEMAP_TILE); tmOps.add(0); tmOps.add(f(100f)); tmOps.add(1); tmOps.add(0); appendStr(tmOps, "store"); appendStr(tmOps, "L2");
        tmOps.add(NveChartSpec.OP_TREEMAP_TILE); tmOps.add(0); tmOps.add(f(16f)); tmOps.add(2); tmOps.add(ChartModel.TILE_FLAG_HATCHED); appendStr(tmOps, "legacy"); appendStr(tmOps, "L1");
        final ChartModel.Spec tm = ChartModel.Spec.decode(buildSpec(ChartModel.Kind.TREEMAP.wireValue, 0, 0, 0, ChartModel.TreemapWeighting.SQRT.wireValue, 0f, 0f, 3, tmOps));
        assertNotNull(tm);
        assertEquals(1, tm.treemapGroups.size());
        assertTrue(tm.treemapGroups.get(0).items.get(1).hatched);
        final ChartLayout.Treemap layout = ChartLayout.computeTreemap(tm, 640f, 360f);
        assertEquals(1, layout.groups.size());
        assertEquals(2, layout.tiles.size());
        assertTrue(layout.tiles.get(0).normRect.w > 0f && layout.tiles.get(0).normRect.h > 0f);

        // Heatmap
        final List<Integer> hmOps = new ArrayList<>();
        hmOps.add(NveChartSpec.OP_AXIS_LABEL); hmOps.add(ChartModel.AXIS_X); hmOps.add(0); appendStr(hmOps, "Web");
        hmOps.add(NveChartSpec.OP_AXIS_LABEL); hmOps.add(ChartModel.AXIS_Y); hmOps.add(0); appendStr(hmOps, "Charts");
        hmOps.add(NveChartSpec.OP_HEATMAP_CELL); hmOps.add(0); hmOps.add(0); hmOps.add(f(2f)); hmOps.add(1); hmOps.add(0); appendStr(hmOps, "L2");
        final ChartModel.Spec hm = ChartModel.Spec.decode(buildSpec(ChartModel.Kind.HEATMAP.wireValue, 0, 0, 0, 1, 0f, 0f, 3, hmOps));
        assertNotNull(hm);
        assertEquals(1, hm.heatmapCells.size());
        assertEquals("L2", hm.heatmapCells.get(0).label);
        assertEquals(1, ChartLayout.computeHeatmap(hm, new ChartLayout.Rect(0f, 0f, 200f, 100f)).size());
    }

    @Test
    void rejectsMalformedSpecsAndDecodesFromSceneReader() {
        final byte[] valid = sampleLineSpec();
        assertNotNull(ChartModel.Spec.decode(valid));

        // Forged hash
        final byte[] forged = valid.clone();
        forged[4] ^= 1;
        assertNull(ChartModel.Spec.decode(forged));

        // Truncated
        assertNull(ChartModel.Spec.decode(ByteBuffer.wrap(valid), 0, valid.length - 4));
        // Unknown header flag
        assertNull(ChartModel.Spec.decode(buildSpec(0, 1 << 7, 0, 0, 1, 0f, 0f, 0, List.of())));
        // Invalid kind enum
        assertNull(ChartModel.Spec.decode(buildSpec(99, 0, 0, 0, 1, 0f, 0f, 0, List.of())));
        // Negative treemap tile weight
        final List<Integer> negTile = new ArrayList<>();
        negTile.add(NveChartSpec.OP_TREEMAP_TILE); negTile.add(0); negTile.add(f(-1f)); negTile.add(0); negTile.add(0); appendStr(negTile, "bad"); appendStr(negTile, "");
        assertNull(ChartModel.Spec.decode(buildSpec(ChartModel.Kind.TREEMAP.wireValue, 0, 0, 0, 1, 0f, 0f, 1, negTile)));

        // Palette decode + SceneReader roundtrip
        final byte[] palBytes = encodePalette(ChartModel.Palette.DEFAULT_LIGHT);
        final ChartModel.Palette decodedPal = ChartModel.Palette.decode(palBytes);
        assertNotNull(decodedPal);
        assertEquals(ChartModel.Palette.DEFAULT_LIGHT.bg, decodedPal.colorRgba(ChartModel.ColorSlot.BG));
        assertEquals(ChartModel.Palette.DEFAULT_LIGHT.colorRgba(ChartModel.ColorSlot.SERIES0), decodedPal.colorRgba(ChartModel.ColorSlot.SERIES0));

        final PackedSceneBuilder builder = new PackedSceneBuilder(4, 1L, 1);
        builder.node(2, 1, 0f, 0f, 320f, 200f);
        final PackedTable chartTable = builder.table(NveModuleTables.Chart.KEY, 0, NveModuleTables.Chart.WORDS, false);
        chartTable.set(2, NveModuleTables.Chart.SPEC, 101);
        chartTable.set(2, NveModuleTables.Chart.PALETTE, 102);
        chartTable.set(2, NveModuleTables.Chart.TITLE, "Latency");
        chartTable.set(2, NveModuleTables.Chart.ARIA_LABEL, "Frame latency");

        final SceneReader reader = new SceneReader().attach(builder.header(), builder.slabs());
        final ChartModel model = ChartModel.decode(reader, 2, id -> id == 101 ? valid : (id == 102 ? palBytes : null));
        assertNotNull(model);
        assertEquals("Latency", model.title);
        assertEquals("Frame latency", model.ariaLabel);
        assertEquals(ChartModel.Kind.LINE, model.spec.kind);
        assertEquals(ChartModel.Palette.DEFAULT_LIGHT.bg, model.palette.bg);
        assertNull(ChartModel.decode(reader, 1, id -> valid));

        // Direct big-endian non-zero-position ByteBuffer zero-copy decode preserves position & byte order.
        final ByteBuffer direct = ByteBuffer.allocateDirect(16 + valid.length + 8);
        direct.position(16);
        direct.put(valid);
        direct.position(16);
        direct.limit(16 + valid.length);
        direct.order(ByteOrder.BIG_ENDIAN);
        final ChartModel.Spec directDecoded = ChartModel.Spec.decode(direct, 16, valid.length);
        assertNotNull(directDecoded);
        assertEquals(model.spec.contentHash, directDecoded.contentHash);
        assertEquals(16, direct.position());
        assertEquals(ByteOrder.BIG_ENDIAN, direct.order());
    }
}
