package dev.nve.modules.charts;

import static org.junit.Assert.*;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import dev.nve.host.Xxh64;
import dev.nve.modules.charts.generated.NveChartSpec;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public final class ChartCanvasViewTest {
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

    private static byte[] buildSpec(int kind, int flags, int opCount, List<Integer> ops) {
        final ByteBuffer buf = ByteBuffer.allocate((10 + ops.size()) * 4).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(0, opCount);
        buf.putInt(12, kind);
        buf.putInt(16, flags);
        buf.putInt(28, ChartModel.TreemapWeighting.SQRT.wireValue);
        for (int i = 0; i < ops.size(); i++) buf.putInt(40 + i * 4, ops.get(i));
        final byte[] bytes = buf.array();
        final long hash = Xxh64.hash(bytes, 12, bytes.length - 12, 0L);
        buf.putInt(4, (int) hash);
        buf.putInt(8, (int) (hash >>> 32));
        return bytes;
    }

    private static final class RecordingCanvas extends Canvas {
        final List<String> texts = new ArrayList<>();
        int circles;
        int lines;
        int clips;

        RecordingCanvas(Bitmap bmp) {
            super(bmp);
        }

        @Override
        public void drawText(String text, float x, float y, Paint paint) {
            texts.add(text);
            super.drawText(text, x, y, paint);
        }

        @Override
        public void drawCircle(float cx, float cy, float radius, Paint paint) {
            circles++;
            super.drawCircle(cx, cy, radius, paint);
        }

        @Override
        public void drawLine(float startX, float startY, float stopX, float stopY, Paint paint) {
            lines++;
            super.drawLine(startX, startY, stopX, stopY, paint);
        }

        @Override
        public boolean clipRect(RectF rect) {
            clips++;
            return super.clipRect(rect);
        }

        @Override
        public boolean clipRect(float left, float top, float right, float bottom) {
            clips++;
            return super.clipRect(left, top, right, bottom);
        }
    }

    @Test
    public void drawsAllSevenKindsAndSetsContentDescription() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final ChartCanvasView view = new ChartCanvasView(ctx);
        final Bitmap bmp = Bitmap.createBitmap(320, 180, Bitmap.Config.ARGB_8888);
        final Canvas canvas = new Canvas(bmp);

        for (ChartModel.Kind kind : ChartModel.Kind.values()) {
            final List<Integer> ops = new ArrayList<>();
            int count = 0;
            if (kind == ChartModel.Kind.TREEMAP) {
                ops.add(NveChartSpec.OP_TREEMAP_GROUP); ops.add(0); ops.add(0); ops.add(0); appendStr(ops, "Core"); count++;
                ops.add(NveChartSpec.OP_TREEMAP_TILE); ops.add(0); ops.add(f(25f)); ops.add(1); ops.add(ChartModel.TILE_FLAG_HATCHED); appendStr(ops, "charts"); appendStr(ops, "L2"); count++;
            } else if (kind == ChartModel.Kind.HEATMAP) {
                ops.add(NveChartSpec.OP_HEATMAP_CELL); ops.add(0); ops.add(0); ops.add(f(2f)); ops.add(1); ops.add(0); appendStr(ops, "L2"); count++;
            } else {
                ops.add(NveChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(0); appendStr(ops, "Q1"); count++;
                ops.add(NveChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(1); appendStr(ops, "Q2"); count++;
                ops.add(NveChartSpec.OP_SERIES_META); ops.add(0); ops.add(0); ops.add(ChartModel.SERIES_FLAG_AREA_FILL); appendStr(ops, "S0"); count++;
                ops.add(NveChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(0f)); ops.add(f(30f)); appendStr(ops, ""); count++;
                ops.add(NveChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(1f)); ops.add(f(80f)); appendStr(ops, ""); count++;
                ops.add(NveChartSpec.OP_REFERENCE_LINE); ops.add(ChartModel.AXIS_Y); ops.add(f(60f)); ops.add(ChartModel.ColorSlot.THRESHOLD.wireValue); ops.add(ChartModel.REF_LINE_FLAG_DASHED); appendStr(ops, "Budget"); count++;
            }
            final int flags = ChartModel.FLAG_SHOW_AXES | ChartModel.FLAG_SHOW_GRID;
            final ChartModel.Spec spec = ChartModel.Spec.decode(buildSpec(kind.wireValue, flags, count, ops));
            assertNotNull("failed to decode " + kind, spec);
            final ChartModel model = new ChartModel(spec, ChartModel.Palette.DEFAULT_DARK, kind.name(), "A11y " + kind.name());
            view.setModel(model);
            assertEquals("A11y " + kind.name(), view.getContentDescription());
            ChartCanvasView.drawChart(canvas, model, 320f, 180f);
        }
    }

    @Test
    public void rendersSinglePointDotLegendHorizLabelsHeatmapLabelsAndTreemapHatch() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final Bitmap bmp = Bitmap.createBitmap(400, 240, Bitmap.Config.ARGB_8888);

        // 1. Single-point LINE with legend + AXIS_X ref line -> draws circle + legend text + ref label
        {
            final List<Integer> ops = new ArrayList<>();
            ops.add(NveChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(0); appendStr(ops, "Now");
            ops.add(NveChartSpec.OP_SERIES_META); ops.add(0); ops.add(0); ops.add(0); appendStr(ops, "Latency");
            ops.add(NveChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(0f)); ops.add(f(42f)); appendStr(ops, "");
            ops.add(NveChartSpec.OP_REFERENCE_LINE); ops.add(ChartModel.AXIS_X); ops.add(f(0f)); ops.add(13); ops.add(1); appendStr(ops, "Deploy");
            final int flags = ChartModel.FLAG_SHOW_AXES | ChartModel.FLAG_SHOW_LEGEND;
            final ChartModel.Spec spec = ChartModel.Spec.decode(buildSpec(ChartModel.Kind.LINE.wireValue, flags, 4, ops));
            assertNotNull(spec);
            final ChartModel model = new ChartModel(spec, ChartModel.Palette.DEFAULT_DARK, "T", "A");
            final ChartCanvasView view = new ChartCanvasView(ctx);
            view.setModel(model);
            view.layout(0, 0, 400, 240);
            final RecordingCanvas rec = new RecordingCanvas(bmp);
            view.draw(rec);
            assertEquals("single-point line must draw a dot", 1, rec.circles);
            assertTrue("legend series name must render: " + rec.texts, rec.texts.contains("Latency"));
            assertTrue("AXIS_X ref label must render: " + rec.texts, rec.texts.contains("Deploy"));
            // Second steady-state draw reuses cached layout cleanly.
            view.draw(rec);
            assertEquals(2, rec.circles);
        }

        // 2. Horizontal bar -> draws category labels on left margin
        {
            final List<Integer> ops = new ArrayList<>();
            ops.add(NveChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(0); appendStr(ops, "Web");
            ops.add(NveChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(1); appendStr(ops, "Skia");
            ops.add(NveChartSpec.OP_SERIES_META); ops.add(0); ops.add(1); ops.add(0); appendStr(ops, "FPS");
            ops.add(NveChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(0f)); ops.add(f(60f)); appendStr(ops, "");
            ops.add(NveChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(1f)); ops.add(f(120f)); appendStr(ops, "");
            final int flags = ChartModel.FLAG_SHOW_AXES | ChartModel.FLAG_HORIZONTAL;
            final ChartModel.Spec spec = ChartModel.Spec.decode(buildSpec(ChartModel.Kind.BAR.wireValue, flags, 5, ops));
            assertNotNull(spec);
            final RecordingCanvas rec = new RecordingCanvas(bmp);
            ChartCanvasView.drawChart(rec, new ChartModel(spec, ChartModel.Palette.DEFAULT_DARK, "", ""), 400f, 240f, 2f);
            assertTrue("horizontal bar category Web must render: " + rec.texts, rec.texts.contains("Web"));
            assertTrue("horizontal bar category Skia must render: " + rec.texts, rec.texts.contains("Skia"));
        }

        // 3. Heatmap -> draws X labels, Y labels, and clipped cell labels
        {
            final List<Integer> ops = new ArrayList<>();
            ops.add(NveChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(0); appendStr(ops, "Apple");
            ops.add(NveChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_Y); ops.add(0); appendStr(ops, "Charts");
            ops.add(NveChartSpec.OP_HEATMAP_CELL); ops.add(0); ops.add(0); ops.add(f(3f)); ops.add(1); ops.add(0); appendStr(ops, "L3");
            final ChartModel.Spec spec = ChartModel.Spec.decode(buildSpec(ChartModel.Kind.HEATMAP.wireValue, 0, 3, ops));
            assertNotNull(spec);
            final RecordingCanvas rec = new RecordingCanvas(bmp);
            ChartCanvasView.drawChart(rec, new ChartModel(spec, ChartModel.Palette.DEFAULT_DARK, "", ""), 400f, 240f);
            assertTrue("heatmap X label must render: " + rec.texts, rec.texts.contains("Apple"));
            assertTrue("heatmap Y label must render: " + rec.texts, rec.texts.contains("Charts"));
            assertTrue("heatmap cell label must render: " + rec.texts, rec.texts.contains("L3"));
            assertTrue("heatmap text must clip", rec.clips > 0);
        }

        // 4. Hatched treemap -> draws diagonal hatch strokes and clips text
        {
            final List<Integer> ops = new ArrayList<>();
            ops.add(NveChartSpec.OP_TREEMAP_GROUP); ops.add(0); ops.add(0); ops.add(0); appendStr(ops, "Core");
            ops.add(NveChartSpec.OP_TREEMAP_TILE); ops.add(0); ops.add(f(100f)); ops.add(2); ops.add(ChartModel.TILE_FLAG_HATCHED); appendStr(ops, "legacy"); appendStr(ops, "L1");
            final ChartModel.Spec spec = ChartModel.Spec.decode(buildSpec(ChartModel.Kind.TREEMAP.wireValue, 0, 2, ops));
            assertNotNull(spec);
            final RecordingCanvas rec = new RecordingCanvas(bmp);
            ChartCanvasView.drawChart(rec, new ChartModel(spec, ChartModel.Palette.DEFAULT_DARK, "", ""), 400f, 240f);
            assertTrue("hatched treemap tile must draw diagonal hatch strokes: lines=" + rec.lines, rec.lines >= 10);
            assertTrue("treemap header must render: " + rec.texts, rec.texts.contains("Core"));
            assertTrue("treemap tile label must render: " + rec.texts, rec.texts.contains("legacy"));
            assertTrue("treemap tile detail must render: " + rec.texts, rec.texts.contains("L1"));
            assertTrue("treemap hatch and text must clip", rec.clips >= 2);
        }
    }
}
