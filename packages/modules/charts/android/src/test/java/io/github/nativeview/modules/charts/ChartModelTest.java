package io.github.nativeview.modules.charts;

import static org.junit.jupiter.api.Assertions.*;

import io.github.nativeview.host.PackedSceneBuilder;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.charts.generated.NvChartSpec;
import io.github.nativeview.modules.charts.generated.NvChartsTables;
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
        ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X_TITLE); ops.add(0); appendStr(ops, "Month"); count++;
        ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_Y_TITLE); ops.add(0); appendStr(ops, "Score"); count++;
        final String[] months = {"Jan", "Feb", "Mar"};
        for (int i = 0; i < months.length; i++) {
            ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(i); appendStr(ops, months[i]); count++;
        }
        ops.add(NvChartSpec.OP_SERIES_META); ops.add(0); ops.add(0); ops.add(ChartModel.SERIES_FLAG_AREA_FILL); appendStr(ops, "L2+"); count++;
        final float[] ys = {20f, 55f, 88f};
        for (int i = 0; i < ys.length; i++) {
            ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(i)); ops.add(f(ys[i])); appendStr(ops, ""); count++;
        }
        ops.add(NvChartSpec.OP_REFERENCE_LINE); ops.add(ChartModel.AXIS_Y); ops.add(f(80f)); ops.add(ChartModel.ColorSlot.THRESHOLD.wireValue); ops.add(ChartModel.REF_LINE_FLAG_DASHED); appendStr(ops, "Target 80%"); count++;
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
            ops.add(NvChartSpec.OP_SERIES_META); ops.add(0); ops.add(1); ops.add(0); appendStr(ops, "S0");
            ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(0f)); ops.add(f(25f)); appendStr(ops, "A");
            ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(1f)); ops.add(f(50f)); appendStr(ops, "B");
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
        tmOps.add(NvChartSpec.OP_TREEMAP_GROUP); tmOps.add(0); tmOps.add(0); tmOps.add(0); appendStr(tmOps, "Core");
        tmOps.add(NvChartSpec.OP_TREEMAP_TILE); tmOps.add(0); tmOps.add(f(100f)); tmOps.add(1); tmOps.add(0); appendStr(tmOps, "store"); appendStr(tmOps, "L2");
        tmOps.add(NvChartSpec.OP_TREEMAP_TILE); tmOps.add(0); tmOps.add(f(16f)); tmOps.add(2); tmOps.add(ChartModel.TILE_FLAG_HATCHED); appendStr(tmOps, "legacy"); appendStr(tmOps, "L1");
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
        hmOps.add(NvChartSpec.OP_AXIS_LABEL); hmOps.add(ChartModel.AXIS_X); hmOps.add(0); appendStr(hmOps, "Web");
        hmOps.add(NvChartSpec.OP_AXIS_LABEL); hmOps.add(ChartModel.AXIS_Y); hmOps.add(0); appendStr(hmOps, "Charts");
        hmOps.add(NvChartSpec.OP_HEATMAP_CELL); hmOps.add(0); hmOps.add(0); hmOps.add(f(2f)); hmOps.add(1); hmOps.add(0); appendStr(hmOps, "L2");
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
        assertNull(ChartModel.Spec.decode(buildSpec(0, 1 << 10, 0, 0, 1, 0f, 0f, 0, List.of())));
        // Invalid kind enum
        assertNull(ChartModel.Spec.decode(buildSpec(99, 0, 0, 0, 1, 0f, 0f, 0, List.of())));
        // Negative treemap tile weight
        final List<Integer> negTile = new ArrayList<>();
        negTile.add(NvChartSpec.OP_TREEMAP_TILE); negTile.add(0); negTile.add(f(-1f)); negTile.add(0); negTile.add(0); appendStr(negTile, "bad"); appendStr(negTile, "");
        assertNull(ChartModel.Spec.decode(buildSpec(ChartModel.Kind.TREEMAP.wireValue, 0, 0, 0, 1, 0f, 0f, 1, negTile)));

        // Palette decode + SceneReader roundtrip
        final byte[] palBytes = encodePalette(ChartModel.Palette.DEFAULT_LIGHT);
        final ChartModel.Palette decodedPal = ChartModel.Palette.decode(palBytes);
        assertNotNull(decodedPal);
        assertEquals(ChartModel.Palette.DEFAULT_LIGHT.bg, decodedPal.colorRgba(ChartModel.ColorSlot.BG));
        assertEquals(ChartModel.Palette.DEFAULT_LIGHT.colorRgba(ChartModel.ColorSlot.SERIES0), decodedPal.colorRgba(ChartModel.ColorSlot.SERIES0));

        final PackedSceneBuilder builder = new PackedSceneBuilder(4, 1L, 1);
        builder.node(2, 1, 0f, 0f, 320f, 200f);
        final PackedTable chartTable = builder.table(NvChartsTables.Chart.KEY, 0, NvChartsTables.Chart.WORDS, false);
        chartTable.set(2, NvChartsTables.Chart.SPEC, 101);
        chartTable.set(2, NvChartsTables.Chart.PALETTE, 102);
        chartTable.set(2, NvChartsTables.Chart.TITLE, "Latency");
        chartTable.set(2, NvChartsTables.Chart.ARIA_LABEL, "Frame latency");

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

    private static byte[] wordsToBytes(int[] words) {
        final ByteBuffer buf = ByteBuffer.allocate(words.length * 4).order(ByteOrder.LITTLE_ENDIAN);
        for (int i = 0; i < words.length; i++) buf.putInt(i * 4, words[i]);
        return buf.array();
    }

    @Test
    void decodesPinnedRustParityVectorAndPalette() {
        // Exact canonical words emitted by Rust `ChartSpec::write_words` + `ChartPalette::write_words`
        // (`packages/modules/charts/src/tests.rs::parity_vector_rust_emitted_bytes_and_hash_are_pinned`).
        final long expectedHash = 0xfbfaaff05e19f1f4L;
        final int[] rustSpecWords = new int[] {
            0x0000000c, 0x5e19f1f4, 0xfbfaaff0, 0x00000002, 0x0000003e, 0x00000000, 0x00000002,
            0x00000001, 0x00000000, 0x42c80000, 0x00000001, 0x00000002, 0x00000000, 0x00000003,
            0x006e6f4d, 0x00000001, 0x00000003, 0x00000000, 0x00000003, 0x00746350, 0x00000001,
            0x00000000, 0x00000000, 0x00000002, 0x00003151, 0x00000001, 0x00000000, 0x00000001,
            0x00000002, 0x00003251, 0x00000001, 0x00000001, 0x00000000, 0x00000002, 0x00003052,
            0x00000002, 0x00000000, 0x00000000, 0x00000003, 0x00000003, 0x002b324c, 0x00000003,
            0x00000000, 0x00000000, 0x41cc0000, 0x00000001, 0x00000041, 0x00000003, 0x00000000,
            0x3f800000, 0x42a40000, 0x00000004, 0x6b616550, 0x00000004, 0x00000001, 0x42a00000,
            0x0000000d, 0x00000001, 0x00000003, 0x004f4c53, 0x00000005, 0x00000000, 0x00000001,
            0x00000000, 0x00000004, 0x65726f43, 0x00000006, 0x00000000, 0x42440000, 0x00000002,
            0x00000001, 0x00000006, 0x72616863, 0x00007374, 0x00000002, 0x0000324c, 0x00000007,
            0x00000000, 0x00000001, 0x40400000, 0x00000003, 0x00000000, 0x00000002, 0x00004b4f,
        };
        final int[] rustPalWords = new int[] {
            0xffffffff, 0xfff5f4f4, 0x1e1b1818, 0xff7a7171, 0xff1b1818, 0xff5b5252, 0xffc78402,
            0xff0953b4, 0xffc78402, 0xff699605, 0xff0953b4, 0xffed3a7c, 0xff481de1, 0xff695547,
        };

        final ChartModel.Spec spec = ChartModel.Spec.decode(wordsToBytes(rustSpecWords));
        assertNotNull(spec);
        assertEquals(expectedHash, spec.contentHash);
        assertEquals(ChartModel.Kind.LINE, spec.kind);
        assertFalse(spec.horizontal);
        assertTrue(spec.showGrid && spec.showAxes && spec.showLegend);
        assertEquals(ChartModel.AxisScale.LINEAR, spec.yScale);
        assertEquals(ChartModel.AxisFormat.PERCENT, spec.yFormat);
        assertEquals(ChartModel.TreemapWeighting.SQRT, spec.weighting);
        assertTrue(spec.hasYMin && spec.hasYMax);
        assertEquals(0f, spec.yMin);
        assertEquals(100f, spec.yMax);
        assertEquals("Mon", spec.xTitle);
        assertEquals("Pct", spec.yTitle);
        assertEquals(List.of("Q1", "Q2"), spec.xLabels);
        assertEquals(List.of("R0"), spec.yLabels);
        assertEquals(1, spec.series.size());
        assertEquals("L2+", spec.series.get(0).name);
        assertTrue(spec.series.get(0).areaFill && spec.series.get(0).dashed);
        assertEquals(2, spec.series.get(0).points.size());
        assertEquals(25.5f, spec.series.get(0).points.get(0).y);
        assertEquals("A", spec.series.get(0).points.get(0).label);
        assertEquals(82f, spec.series.get(0).points.get(1).y);
        assertEquals("Peak", spec.series.get(0).points.get(1).label);
        assertEquals(1, spec.referenceLines.size());
        assertEquals("SLO", spec.referenceLines.get(0).label);
        assertEquals(1, spec.treemapGroups.size());
        assertEquals("Core", spec.treemapGroups.get(0).label);
        assertEquals("charts", spec.treemapGroups.get(0).items.get(0).label);
        assertEquals("L2", spec.treemapGroups.get(0).items.get(0).detail);
        assertTrue(spec.treemapGroups.get(0).items.get(0).hatched);
        assertEquals(1, spec.heatmapCells.size());
        assertEquals("OK", spec.heatmapCells.get(0).label);

        final ChartModel.Palette pal = ChartModel.Palette.decode(wordsToBytes(rustPalWords));
        assertNotNull(pal);
        assertEquals(ChartModel.Palette.DEFAULT_LIGHT.bg, pal.bg);
        assertEquals(ChartModel.Palette.DEFAULT_LIGHT.colorRgba(ChartModel.ColorSlot.SERIES5), pal.colorRgba(ChartModel.ColorSlot.SERIES5));
    }

    @Test
    void rejectsAllSeventeenOpViolationsMalformedWireAndEdgeCaseAxes() {
        final int one = f(1f);
        final int[][] badOps = new int[][] {
            {1, 8, 0, 0},
            {1, ChartModel.AXIS_X, ChartModel.MAX_AXIS_LABELS, 0},
            {2, ChartModel.MAX_CHART_SERIES, 0, 0, 0},
            {2, 0, ChartModel.COLOR_SLOT_COUNT, 0, 0},
            {2, 0, 0, 1 << 7, 0},
            {3, ChartModel.MAX_CHART_SERIES, 0, one, 0},
            {4, 2, one, 0, 0, 0},
            {4, ChartModel.AXIS_Y, one, ChartModel.COLOR_SLOT_COUNT, 0, 0},
            {4, ChartModel.AXIS_Y, one, 0, 1 << 3, 0},
            {5, ChartModel.MAX_TREEMAP_GROUPS, 0, 0, 0},
            {5, 0, 0, 1, 0},
            {6, ChartModel.MAX_TREEMAP_GROUPS, one, 0, 0, 0, 0},
            {6, 0, one, 0, 1 << 2, 0, 0},
            {7, ChartModel.MAX_HEATMAP_DIM, 0, one, 0, 0, 0},
            {7, 0, -1, one, 0, 0, 0}, // 0xFFFF_FFFF (unsigned u32::MAX)
            {7, 0, 0, one, 99, 0, 0},
            {7, 0, 0, one, 0, 1, 0},
        };
        for (int idx = 0; idx < badOps.length; idx++) {
            final List<Integer> op = new ArrayList<>();
            for (int w : badOps[idx]) op.add(w);
            assertNull(ChartModel.Spec.decode(buildSpec(2, 0, 0, 0, 0, 0f, 0f, 1, op)), "bad op #" + idx);
        }

        // Invalid UTF-8 & non-zero StrSlice padding (signed with valid hash)
        assertNull(ChartModel.Spec.decode(buildSpec(0, 0, 0, 0, 0, 0f, 0f, 1, List.of(2, 0, 0, 0, 2, 0x0000FEFF))));
        assertNull(ChartModel.Spec.decode(buildSpec(0, 0, 0, 0, 0, 0f, 0f, 1, List.of(2, 0, 0, 0, 2, 0x00016B6F))));

        // Every unaligned truncation prefix & 1..4 trailing bytes
        final byte[] valid = sampleLineSpec();
        for (int cut = 0; cut < valid.length; cut++) {
            assertNull(ChartModel.Spec.decode(ByteBuffer.wrap(valid), 0, cut), "cut " + cut);
        }
        for (int extra = 1; extra <= 4; extra++) {
            final byte[] trailing = new byte[valid.length + extra];
            System.arraycopy(valid, 0, trailing, 0, valid.length);
            assertNull(ChartModel.Spec.decode(trailing), "trailing " + extra);
        }

        // Short Palette series padding uses distinct DEFAULT_DARK series colors
        final ChartModel.Palette shortPal = new ChartModel.Palette(0, 0, 0, 0, 0, 0, 0, 0, new int[] {0xFF112233});
        assertEquals(0xFF112233, shortPal.colorRgba(ChartModel.ColorSlot.SERIES0));
        assertEquals(ChartModel.Palette.DEFAULT_DARK.colorRgba(ChartModel.ColorSlot.SERIES1), shortPal.colorRgba(ChartModel.ColorSlot.SERIES1));
        assertEquals(ChartModel.Palette.DEFAULT_DARK.colorRgba(ChartModel.ColorSlot.SERIES2), shortPal.colorRgba(ChartModel.ColorSlot.SERIES2));
        assertNotEquals(shortPal.colorRgba(ChartModel.ColorSlot.SERIES1), shortPal.colorRgba(ChartModel.ColorSlot.SERIES2));

        // Constant negative series: lo < -25 < hi (not inverted!)
        final List<Integer> negOps = List.of(3, 0, f(0f), f(-25f), 0, 3, 0, f(1f), f(-25f), 0);
        final ChartModel.Spec negSpec = ChartModel.Spec.decode(buildSpec(ChartModel.Kind.LINE.wireValue, 0, 0, 1, 0, 0f, 0f, 2, negOps));
        assertNotNull(negSpec);
        final ChartLayout.Axis negAxis = ChartLayout.computeValueAxis(negSpec, 5);
        assertTrue(negAxis.min < -25f && negAxis.max > -25f, "min=" + negAxis.min + " max=" + negAxis.max);

        // Sub-unit log10 (0.001..0.5) & decade stride thinning on huge log10 span
        final List<Integer> subLogOps = List.of(3, 0, f(0f), f(-2f), 0, 3, 0, f(1f), f(0.001f), 0, 3, 0, f(2f), f(0.5f), 0);
        final ChartModel.Spec subLogSpec = ChartModel.Spec.decode(buildSpec(ChartModel.Kind.LINE.wireValue, 0, ChartModel.AxisScale.LOG10.wireValue, 1, 0, 0f, 0f, 3, subLogOps));
        assertNotNull(subLogSpec);
        final ChartLayout.Axis subLogAxis = ChartLayout.computeValueAxis(subLogSpec, 5);
        assertEquals(0.001f, subLogAxis.min, 1e-6f);
        assertEquals(1f, subLogAxis.max, 1e-6f);

        // Float.MAX_VALUE stays finite (no +Infinity) & >= 9e18 formatting never saturates Long.MAX_VALUE
        final List<Integer> maxOps = List.of(3, 0, f(0f), f(Float.MAX_VALUE), 0);
        final ChartModel.Spec maxSpec = ChartModel.Spec.decode(buildSpec(ChartModel.Kind.LINE.wireValue, 0, 0, 1, 0, 0f, 0f, 1, maxOps));
        assertNotNull(maxSpec);
        final ChartLayout.Axis maxAxis = ChartLayout.computeValueAxis(maxSpec, 5);
        assertTrue(Float.isFinite(maxAxis.max) && Float.isFinite(maxAxis.min));
        for (ChartLayout.AxisTick tick : maxAxis.ticks) {
            assertTrue(Float.isFinite(tick.value));
            assertFalse(tick.label.contains("9223372036854775807"), "saturated: " + tick.label);
        }
        assertFalse(ChartLayout.formatAxisValue(1.0e24, ChartModel.AxisFormat.DURATION_NS).contains("9223372036854775807"));

        // horizontal=true on LINE is ignored by isHorizontalBar
        final ChartModel.Spec horizLine = ChartModel.Spec.decode(buildSpec(ChartModel.Kind.LINE.wireValue, ChartModel.FLAG_HORIZONTAL, 0, 1, 0, 0f, 0f, 0, List.of()));
        assertNotNull(horizLine);
        assertFalse(ChartLayout.isHorizontalBar(horizLine));
    }

    @Test
    void decodesSelectionFromSceneAndHitTestsTreemapAndHeatmap() {
        // Selection value semantics & ChartModel constructors/equals/hashCode
        final ChartModel.Selection s01a = new ChartModel.Selection(0, 1);
        final ChartModel.Selection s01b = new ChartModel.Selection(0, 1);
        final ChartModel.Selection s10 = new ChartModel.Selection(1, 0);
        assertEquals(s01a, s01b);
        assertEquals(s01a.hashCode(), s01b.hashCode());
        assertNotEquals(s01a, s10);
        assertNotEquals(s01a, null);
        assertNotEquals(s01a, "Selection(0, 1)");
        assertEquals("Selection(0, 1)", s01a.toString());

        final byte[] lineBytes = sampleLineSpec();
        final ChartModel.Spec lineSpec = ChartModel.Spec.decode(lineBytes);
        assertNotNull(lineSpec);
        final ChartModel mUnselected4 = new ChartModel(lineSpec, ChartModel.Palette.DEFAULT_DARK, "T", "A");
        final ChartModel mUnselected5 = new ChartModel(lineSpec, ChartModel.Palette.DEFAULT_DARK, "T", "A", null);
        final ChartModel mSelected = new ChartModel(lineSpec, ChartModel.Palette.DEFAULT_DARK, "T", "A", s01a);
        assertNull(mUnselected4.selected);
        assertEquals(mUnselected4, mUnselected5);
        assertEquals(mUnselected4.hashCode(), mUnselected5.hashCode());
        assertNotEquals(mUnselected4, mSelected);
        assertEquals(s01a, mSelected.selected);

        // SceneReader selection decoding: (0, 0), (2, 7), partial (group-only / item-only), and absent
        final PackedSceneBuilder builder = new PackedSceneBuilder(8, 1L, 1);
        for (int n = 2; n <= 6; n++) builder.node(n, 1, 0f, 0f, 320f, 200f);
        final PackedTable chartTable = builder.table(NvChartsTables.Chart.KEY, 0, NvChartsTables.Chart.WORDS, false);
        // Node 2: (0, 0) — tests BIT0_PRESENT encoding of zero indices
        chartTable.set(2, NvChartsTables.Chart.SPEC, 10)
                .set(2, NvChartsTables.Chart.SELECTED_GROUP, 0)
                .set(2, NvChartsTables.Chart.SELECTED_ITEM, 0);
        // Node 3: (2, 7)
        chartTable.set(3, NvChartsTables.Chart.SPEC, 10)
                .set(3, NvChartsTables.Chart.SELECTED_GROUP, 2)
                .set(3, NvChartsTables.Chart.SELECTED_ITEM, 7);
        // Node 4: group only -> null
        chartTable.set(4, NvChartsTables.Chart.SPEC, 10)
                .set(4, NvChartsTables.Chart.SELECTED_GROUP, 1);
        // Node 5: item only -> null
        chartTable.set(5, NvChartsTables.Chart.SPEC, 10)
                .set(5, NvChartsTables.Chart.SELECTED_ITEM, 3);
        // Node 6: neither -> null
        chartTable.set(6, NvChartsTables.Chart.SPEC, 10);

        final SceneReader reader = new SceneReader().attach(builder.header(), builder.slabs());
        final ChartModel m2 = ChartModel.decode(reader, 2, id -> lineBytes);
        final ChartModel m3 = ChartModel.decode(reader, 3, id -> lineBytes);
        final ChartModel m4 = ChartModel.decode(reader, 4, id -> lineBytes);
        final ChartModel m5 = ChartModel.decode(reader, 5, id -> lineBytes);
        final ChartModel m6 = ChartModel.decode(reader, 6, id -> lineBytes);
        assertEquals(new ChartModel.Selection(0, 0), m2.selected);
        assertEquals(new ChartModel.Selection(2, 7), m3.selected);
        assertNull(m4.selected);
        assertNull(m5.selected);
        assertNull(m6.selected);

        // Treemap hit-testing across 2 groups / 3 tiles at 1x and 2x density
        final List<Integer> tmOps = new ArrayList<>();
        tmOps.add(NvChartSpec.OP_TREEMAP_GROUP); tmOps.add(0); tmOps.add(0); tmOps.add(0); appendStr(tmOps, "Core");
        tmOps.add(NvChartSpec.OP_TREEMAP_TILE); tmOps.add(0); tmOps.add(f(80f)); tmOps.add(0); tmOps.add(0); appendStr(tmOps, "abi"); appendStr(tmOps, "L2");
        tmOps.add(NvChartSpec.OP_TREEMAP_TILE); tmOps.add(0); tmOps.add(f(40f)); tmOps.add(1); tmOps.add(0); appendStr(tmOps, "store"); appendStr(tmOps, "L2");
        tmOps.add(NvChartSpec.OP_TREEMAP_GROUP); tmOps.add(1); tmOps.add(2); tmOps.add(0); appendStr(tmOps, "Modules");
        tmOps.add(NvChartSpec.OP_TREEMAP_TILE); tmOps.add(1); tmOps.add(f(60f)); tmOps.add(2); tmOps.add(0); appendStr(tmOps, "charts"); appendStr(tmOps, "L3");
        final ChartModel.Spec tmSpec = ChartModel.Spec.decode(buildSpec(
                ChartModel.Kind.TREEMAP.wireValue, 0, 0, 0, ChartModel.TreemapWeighting.SQRT.wireValue, 0f, 0f, 5, tmOps));
        assertNotNull(tmSpec);

        for (float density : new float[] {1f, 2f}) {
            final float w = 640f * density;
            final float h = 360f * density;
            final ChartLayout.Rect plot = ChartLayout.computePlotRect(tmSpec, w, h, density);
            final ChartLayout.Treemap tm = ChartLayout.computeTreemap(tmSpec, plot.w / density, plot.h / density);
            assertEquals(3, tm.tiles.size());
            for (ChartLayout.TreemapTileRect tile : tm.tiles) {
                final float cx = plot.x + (tile.normRect.x + tile.normRect.w * 0.5f) * plot.w;
                final float cy = plot.y + (tile.normRect.y + tile.normRect.h * 0.5f) * plot.h;
                assertEquals(
                        new ChartModel.Selection(tile.groupIdx, tile.itemIdx),
                        ChartLayout.hitTestChart(tmSpec, w, h, cx, cy, density));
            }
            assertNull(ChartLayout.hitTestChart(tmSpec, w, h, Float.NaN, 10f, density));
            assertNull(ChartLayout.hitTestChart(tmSpec, w, h, 10f, Float.POSITIVE_INFINITY, density));
            assertNull(ChartLayout.hitTestChart(tmSpec, w, h, -1f, 50f, density));
            assertNull(ChartLayout.hitTestChart(tmSpec, w, h, w + 5f, 50f, density));
            assertNull(ChartLayout.hitTestChart(tmSpec, w, h, 1f, 1f, density)); // in outer margin
        }

        // Heatmap hit-testing across 2x2 grid
        final List<Integer> hmOps = new ArrayList<>();
        hmOps.add(NvChartSpec.OP_AXIS_LABEL); hmOps.add(ChartModel.AXIS_X); hmOps.add(0); appendStr(hmOps, "Web");
        hmOps.add(NvChartSpec.OP_AXIS_LABEL); hmOps.add(ChartModel.AXIS_X); hmOps.add(1); appendStr(hmOps, "Android");
        hmOps.add(NvChartSpec.OP_AXIS_LABEL); hmOps.add(ChartModel.AXIS_Y); hmOps.add(0); appendStr(hmOps, "Charts");
        hmOps.add(NvChartSpec.OP_AXIS_LABEL); hmOps.add(ChartModel.AXIS_Y); hmOps.add(1); appendStr(hmOps, "Gauge");
        hmOps.add(NvChartSpec.OP_HEATMAP_CELL); hmOps.add(0); hmOps.add(0); hmOps.add(f(2f)); hmOps.add(0); hmOps.add(0); appendStr(hmOps, "L2");
        hmOps.add(NvChartSpec.OP_HEATMAP_CELL); hmOps.add(0); hmOps.add(1); hmOps.add(f(3f)); hmOps.add(1); hmOps.add(0); appendStr(hmOps, "L3");
        hmOps.add(NvChartSpec.OP_HEATMAP_CELL); hmOps.add(1); hmOps.add(0); hmOps.add(f(1f)); hmOps.add(2); hmOps.add(0); appendStr(hmOps, "L1");
        hmOps.add(NvChartSpec.OP_HEATMAP_CELL); hmOps.add(1); hmOps.add(1); hmOps.add(f(2f)); hmOps.add(3); hmOps.add(0); appendStr(hmOps, "L2");
        final ChartModel.Spec hmSpec = ChartModel.Spec.decode(buildSpec(
                ChartModel.Kind.HEATMAP.wireValue, 0, 0, 0, 1, 0f, 0f, 8, hmOps));
        assertNotNull(hmSpec);
        final ChartLayout.Rect hmPlot = ChartLayout.computePlotRect(hmSpec, 400f, 240f);
        final List<ChartLayout.HeatmapCellRect> hmCells = ChartLayout.computeHeatmap(hmSpec, hmPlot);
        assertEquals(4, hmCells.size());
        for (ChartLayout.HeatmapCellRect cell : hmCells) {
            final float cx = cell.rect.x + cell.rect.w * 0.5f;
            final float cy = cell.rect.y + cell.rect.h * 0.5f;
            assertEquals(
                    new ChartModel.Selection(cell.cell.row, cell.cell.col),
                    ChartLayout.hitTestChart(hmSpec, 400f, 240f, cx, cy));
        }
        assertNull(ChartLayout.hitTestChart(hmSpec, 400f, 240f, Float.NaN, 100f));
        assertNull(ChartLayout.hitTestChart(hmSpec, 400f, 240f, 5f, 5f));
        assertNull(ChartLayout.hitTestChart(hmSpec, 400f, 240f, 450f, 100f));

        // Populated Cartesian chart resolves interior hit; out-of-bounds and null spec return null
        assertNotNull(ChartLayout.hitTestChart(lineSpec, 400f, 240f, 200f, 120f));
        assertNull(ChartLayout.hitTestChart(lineSpec, 400f, 240f, -5f, -5f));
        assertNull(ChartLayout.hitTestChart(null, 400f, 240f, 200f, 120f));

        // COMPOSED is recognized as Cartesian (legend + axes + hit-test).
        final List<Integer> compOps = new ArrayList<>();
        compOps.add(NvChartSpec.OP_SERIES_META); compOps.add(0); compOps.add(0); compOps.add(1 << 4); appendStr(compOps, "A");
        compOps.add(NvChartSpec.OP_DATA_POINT); compOps.add(0); compOps.add(f(0f)); compOps.add(f(42f)); appendStr(compOps, "");
        compOps.add(NvChartSpec.OP_DATA_POINT); compOps.add(0); compOps.add(f(1f)); compOps.add(f(84f)); appendStr(compOps, "");
        final ChartModel.Spec compSpec = ChartModel.Spec.decode(buildSpec(
                ChartModel.Kind.COMPOSED.wireValue,
                ChartModel.FLAG_SHOW_GRID | ChartModel.FLAG_SHOW_AXES | ChartModel.FLAG_SHOW_LEGEND,
                0, 0, 1, 0f, 0f, 3, compOps));
        assertNotNull(compSpec);
        assertTrue(ChartLayout.isCartesian(compSpec));
        assertNotNull(ChartLayout.hitTestChart(compSpec, 400f, 240f, 150f, 120f));
    }
}
