package io.github.nativeview.modules.charts;

import static org.junit.Assert.*;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.view.MotionEvent;
import android.view.View;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.charts.generated.NvChartSpec;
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

    private static final class RoundRectCall {
        final Paint.Style style;
        final int color;
        final float strokeWidth;

        RoundRectCall(Paint.Style style, int color, float strokeWidth) {
            this.style = style;
            this.color = color;
            this.strokeWidth = strokeWidth;
        }
    }

    private static final class RecordingCanvas extends Canvas {
        final List<String> texts = new ArrayList<>();
        final List<RoundRectCall> roundRects = new ArrayList<>();
        int circles;
        int lines;
        int clips;

        RecordingCanvas(Bitmap bmp) {
            super(bmp);
        }

        @Override
        public void drawRoundRect(RectF rect, float rx, float ry, Paint paint) {
            roundRects.add(new RoundRectCall(paint.getStyle(), paint.getColor(), paint.getStrokeWidth()));
            super.drawRoundRect(rect, rx, ry, paint);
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
                ops.add(NvChartSpec.OP_TREEMAP_GROUP); ops.add(0); ops.add(0); ops.add(0); appendStr(ops, "Core"); count++;
                ops.add(NvChartSpec.OP_TREEMAP_TILE); ops.add(0); ops.add(f(25f)); ops.add(1); ops.add(ChartModel.TILE_FLAG_HATCHED); appendStr(ops, "charts"); appendStr(ops, "L2"); count++;
            } else if (kind == ChartModel.Kind.HEATMAP) {
                ops.add(NvChartSpec.OP_HEATMAP_CELL); ops.add(0); ops.add(0); ops.add(f(2f)); ops.add(1); ops.add(0); appendStr(ops, "L2"); count++;
            } else {
                ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(0); appendStr(ops, "Q1"); count++;
                ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(1); appendStr(ops, "Q2"); count++;
                ops.add(NvChartSpec.OP_SERIES_META); ops.add(0); ops.add(0); ops.add(ChartModel.SERIES_FLAG_AREA_FILL); appendStr(ops, "S0"); count++;
                ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(0f)); ops.add(f(30f)); appendStr(ops, ""); count++;
                ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(1f)); ops.add(f(80f)); appendStr(ops, ""); count++;
                ops.add(NvChartSpec.OP_REFERENCE_LINE); ops.add(ChartModel.AXIS_Y); ops.add(f(60f)); ops.add(ChartModel.ColorSlot.THRESHOLD.wireValue); ops.add(ChartModel.REF_LINE_FLAG_DASHED); appendStr(ops, "Budget"); count++;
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
            ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(0); appendStr(ops, "Now");
            ops.add(NvChartSpec.OP_SERIES_META); ops.add(0); ops.add(0); ops.add(0); appendStr(ops, "Latency");
            ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(0f)); ops.add(f(42f)); appendStr(ops, "");
            ops.add(NvChartSpec.OP_REFERENCE_LINE); ops.add(ChartModel.AXIS_X); ops.add(f(0f)); ops.add(13); ops.add(1); appendStr(ops, "Deploy");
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
            ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(0); appendStr(ops, "Web");
            ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(1); appendStr(ops, "Skia");
            ops.add(NvChartSpec.OP_SERIES_META); ops.add(0); ops.add(1); ops.add(0); appendStr(ops, "FPS");
            ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(0f)); ops.add(f(60f)); appendStr(ops, "");
            ops.add(NvChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(1f)); ops.add(f(120f)); appendStr(ops, "");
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
            ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(0); appendStr(ops, "Apple");
            ops.add(NvChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_Y); ops.add(0); appendStr(ops, "Charts");
            ops.add(NvChartSpec.OP_HEATMAP_CELL); ops.add(0); ops.add(0); ops.add(f(3f)); ops.add(1); ops.add(0); appendStr(ops, "L3");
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
            ops.add(NvChartSpec.OP_TREEMAP_GROUP); ops.add(0); ops.add(0); ops.add(0); appendStr(ops, "Core");
            ops.add(NvChartSpec.OP_TREEMAP_TILE); ops.add(0); ops.add(f(100f)); ops.add(2); ops.add(ChartModel.TILE_FLAG_HATCHED); appendStr(ops, "legacy"); appendStr(ops, "L1");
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

    @Test
    public void highlightsSelectedTreemapTileAndHeatmapCellWithSkiaParity() {
        final Bitmap bmp = Bitmap.createBitmap(400, 240, Bitmap.Config.ARGB_8888);
        final ChartModel.Palette pal = ChartModel.Palette.DEFAULT_DARK;
        final int focusArgb = pal.colorArgb(ChartModel.ColorSlot.FOCUS);
        final int s1Argb = pal.colorArgb(ChartModel.ColorSlot.SERIES1);

        // Treemap: 2 tiles in group 0, select (0, 1) at 2x density
        {
            final List<Integer> ops = new ArrayList<>();
            ops.add(NvChartSpec.OP_TREEMAP_GROUP); ops.add(0); ops.add(0); ops.add(0); appendStr(ops, "Core");
            ops.add(NvChartSpec.OP_TREEMAP_TILE); ops.add(0); ops.add(f(100f)); ops.add(ChartModel.ColorSlot.SERIES0.wireValue); ops.add(0); appendStr(ops, "a"); appendStr(ops, "");
            ops.add(NvChartSpec.OP_TREEMAP_TILE); ops.add(0); ops.add(f(64f)); ops.add(ChartModel.ColorSlot.SERIES1.wireValue); ops.add(0); appendStr(ops, "b"); appendStr(ops, "");
            final ChartModel.Spec spec = ChartModel.Spec.decode(buildSpec(ChartModel.Kind.TREEMAP.wireValue, 0, 3, ops));
            assertNotNull(spec);

            final RecordingCanvas unselectedRec = new RecordingCanvas(bmp);
            ChartCanvasView.drawChart(unselectedRec, new ChartModel(spec, pal, "", "", null), 400f, 240f, 2f);
            assertTrue("no focus stroke when unselected", unselectedRec.roundRects.stream()
                    .noneMatch(c -> c.style == Paint.Style.STROKE && c.color == focusArgb));

            final RecordingCanvas selectedRec = new RecordingCanvas(bmp);
            ChartCanvasView.drawChart(
                    selectedRec,
                    new ChartModel(spec, pal, "", "", new ChartModel.Selection(0, 1)),
                    400f,
                    240f,
                    2f);
            final int expectedSelectedFill = (s1Argb & 0x00FF_FFFF) | (Math.round(255 * 0.38f) << 24);
            assertEquals("selected treemap tile fill uses 0.38 alpha", 1L, selectedRec.roundRects.stream()
                    .filter(c -> c.style == Paint.Style.FILL && c.color == expectedSelectedFill).count());
            assertEquals("selected treemap tile draws exactly one 2.25*density focus stroke", 1L, selectedRec.roundRects.stream()
                    .filter(c -> c.style == Paint.Style.STROKE
                            && c.color == focusArgb
                            && Math.abs(c.strokeWidth - 4.5f) < 1e-4f).count());
        }

        // Heatmap: 2 cells, select (1, 0) at 1.5x density
        {
            final List<Integer> ops = new ArrayList<>();
            ops.add(NvChartSpec.OP_HEATMAP_CELL); ops.add(0); ops.add(0); ops.add(f(1f)); ops.add(ChartModel.ColorSlot.SERIES0.wireValue); ops.add(0); appendStr(ops, "A");
            ops.add(NvChartSpec.OP_HEATMAP_CELL); ops.add(1); ops.add(0); ops.add(f(2f)); ops.add(ChartModel.ColorSlot.SERIES1.wireValue); ops.add(0); appendStr(ops, "B");
            final ChartModel.Spec spec = ChartModel.Spec.decode(buildSpec(ChartModel.Kind.HEATMAP.wireValue, 0, 2, ops));
            assertNotNull(spec);

            final RecordingCanvas selectedRec = new RecordingCanvas(bmp);
            ChartCanvasView.drawChart(
                    selectedRec,
                    new ChartModel(spec, pal, "", "", new ChartModel.Selection(1, 0)),
                    400f,
                    240f,
                    1.5f);
            final int expectedSelectedFill = (s1Argb & 0x00FF_FFFF) | (Math.round(255 * 0.42f) << 24);
            assertEquals("selected heatmap cell fill uses 0.42 alpha", 1L, selectedRec.roundRects.stream()
                    .filter(c -> c.style == Paint.Style.FILL && c.color == expectedSelectedFill).count());
            assertEquals("selected heatmap cell draws exactly one 2.25*density focus stroke", 1L, selectedRec.roundRects.stream()
                    .filter(c -> c.style == Paint.Style.STROKE
                            && c.color == focusArgb
                            && Math.abs(c.strokeWidth - 2.25f * 1.5f) < 1e-4f).count());
        }
    }

    @Test
    public void invokesOnSelectListenerOnTapAndIgnoresDragCancelAndOutOfBounds() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final ChartCanvasView view = new ChartCanvasView(ctx);
        view.layout(0, 0, 400, 240);

        final List<ChartModel.Selection> hits = new ArrayList<>();
        view.setOnSelectListener(hits::add);

        // Treemap tap selection
        final ChartModel.Spec tmSpec = ChartModel.Spec.decode(ChartTestFixtures.sampleSpec(ChartModel.Kind.TREEMAP));
        assertNotNull(tmSpec);
        view.setModel(new ChartModel(tmSpec, ChartModel.Palette.DEFAULT_DARK, "TM", "TM"));
        final ChartLayout.Rect tmPlot = ChartLayout.computePlotRect(tmSpec, 400f, 240f, 1f);
        final ChartLayout.Treemap tm = ChartLayout.computeTreemap(tmSpec, tmPlot.w, tmPlot.h);
        assertEquals(2, tm.tiles.size());

        for (ChartLayout.TreemapTileRect tile : tm.tiles) {
            final float cx = tmPlot.x + (tile.normRect.x + tile.normRect.w * 0.5f) * tmPlot.w;
            final float cy = tmPlot.y + (tile.normRect.y + tile.normRect.h * 0.5f) * tmPlot.h;
            final MotionEvent down = MotionEvent.obtain(0, 0, MotionEvent.ACTION_DOWN, cx, cy, 0);
            final MotionEvent up = MotionEvent.obtain(0, 10, MotionEvent.ACTION_UP, cx, cy, 0);
            assertTrue(view.onTouchEvent(down));
            assertTrue(view.onTouchEvent(up));
            down.recycle();
            up.recycle();
        }
        assertEquals(2, hits.size());
        assertEquals(new ChartModel.Selection(tm.tiles.get(0).groupIdx, tm.tiles.get(0).itemIdx), hits.get(0));
        assertEquals(new ChartModel.Selection(tm.tiles.get(1).groupIdx, tm.tiles.get(1).itemIdx), hits.get(1));

        // Drag past touch slop does NOT select
        hits.clear();
        final ChartLayout.TreemapTileRect t0 = tm.tiles.get(0);
        final float t0x = tmPlot.x + (t0.normRect.x + t0.normRect.w * 0.5f) * tmPlot.w;
        final float t0y = tmPlot.y + (t0.normRect.y + t0.normRect.h * 0.5f) * tmPlot.h;
        final MotionEvent dragDown = MotionEvent.obtain(0, 0, MotionEvent.ACTION_DOWN, t0x, t0y, 0);
        final MotionEvent dragMove = MotionEvent.obtain(0, 5, MotionEvent.ACTION_MOVE, t0x + 80f, t0y, 0);
        final MotionEvent dragUp = MotionEvent.obtain(0, 10, MotionEvent.ACTION_UP, t0x, t0y, 0);
        assertTrue(view.onTouchEvent(dragDown));
        assertTrue(view.onTouchEvent(dragMove));
        view.onTouchEvent(dragUp);
        dragDown.recycle();
        dragMove.recycle();
        dragUp.recycle();
        assertTrue("drag must not invoke selection", hits.isEmpty());

        // Tap in outer margin does NOT select
        final MotionEvent outDown = MotionEvent.obtain(0, 0, MotionEvent.ACTION_DOWN, 1f, 1f, 0);
        final MotionEvent outUp = MotionEvent.obtain(0, 10, MotionEvent.ACTION_UP, 1f, 1f, 0);
        view.onTouchEvent(outDown);
        view.onTouchEvent(outUp);
        outDown.recycle();
        outUp.recycle();
        assertTrue("margin tap must not invoke selection", hits.isEmpty());

        // Heatmap tap selection: unmatched ACTION_UP is ignored; ACTION_DOWN + ACTION_UP selects
        final ChartModel.Spec hmSpec = ChartModel.Spec.decode(ChartTestFixtures.sampleSpec(ChartModel.Kind.HEATMAP));
        assertNotNull(hmSpec);
        view.setModel(new ChartModel(hmSpec, ChartModel.Palette.DEFAULT_DARK, "HM", "HM"));
        final ChartLayout.Rect hmPlot = ChartLayout.computePlotRect(hmSpec, 400f, 240f, 1f);
        final ChartLayout.HeatmapCellRect cell = ChartLayout.computeHeatmap(hmSpec, hmPlot, 1f).get(0);
        final float hx = cell.rect.x + cell.rect.w * 0.5f;
        final float hy = cell.rect.y + cell.rect.h * 0.5f;
        final MotionEvent orphanUp = MotionEvent.obtain(0, 10, MotionEvent.ACTION_UP, hx, hy, 0);
        view.onTouchEvent(orphanUp);
        orphanUp.recycle();
        assertTrue("unmatched ACTION_UP must not fire selection", hits.isEmpty());
        final MotionEvent hmDown = MotionEvent.obtain(0, 20, MotionEvent.ACTION_DOWN, hx, hy, 0);
        final MotionEvent hmUp = MotionEvent.obtain(0, 30, MotionEvent.ACTION_UP, hx, hy, 0);
        assertTrue(view.onTouchEvent(hmDown));
        assertTrue(view.onTouchEvent(hmUp));
        hmDown.recycle();
        hmUp.recycle();
        assertEquals(List.of(new ChartModel.Selection(0, 0)), hits);

        // Bar chart dispatches tap selection on interior bars
        hits.clear();
        final ChartModel.Spec barSpec = ChartModel.Spec.decode(ChartTestFixtures.sampleSpec(ChartModel.Kind.BAR));
        assertNotNull(barSpec);
        view.setModel(new ChartModel(barSpec, ChartModel.Palette.DEFAULT_DARK, "BAR", "BAR"));
        final MotionEvent barDown = MotionEvent.obtain(0, 0, MotionEvent.ACTION_DOWN, 200f, 120f, 0);
        final MotionEvent barUp = MotionEvent.obtain(0, 10, MotionEvent.ACTION_UP, 200f, 120f, 0);
        assertTrue(view.onTouchEvent(barDown));
        assertTrue(view.onTouchEvent(barUp));
        barDown.recycle();
        barUp.recycle();
        assertFalse("tapping a populated bar must fire selection", hits.isEmpty());
    }

    @Test
    public void preservesTapAcrossSameKindSetModelAndCancelsOnKindChangeOrDetach() {
        final ChartCanvasView view = new ChartCanvasView(RuntimeEnvironment.getApplication());
        view.measure(
                View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(240, View.MeasureSpec.EXACTLY));
        view.layout(0, 0, 400, 240);
        final List<ChartModel.Selection> hits = new ArrayList<>();
        view.setOnSelectListener(hits::add);

        final ChartModel.Spec hmSpec = ChartModel.Spec.decode(ChartTestFixtures.sampleSpec(ChartModel.Kind.HEATMAP));
        assertNotNull(hmSpec);
        view.setModel(new ChartModel(hmSpec, ChartModel.Palette.DEFAULT_DARK, "HM1", "HM1"));
        final ChartLayout.Rect hmPlot = ChartLayout.computePlotRect(hmSpec, 400f, 240f, 1f);
        final ChartLayout.HeatmapCellRect cell = ChartLayout.computeHeatmap(hmSpec, hmPlot, 1f).get(0);
        final float hx = cell.rect.x + cell.rect.w * 0.5f;
        final float hy = cell.rect.y + cell.rect.h * 0.5f;

        // Same-kind live frame update between ACTION_DOWN and ACTION_UP must preserve the tap!
        final MotionEvent down1 = MotionEvent.obtain(0, 10, MotionEvent.ACTION_DOWN, hx, hy, 0);
        assertTrue(view.onTouchEvent(down1));
        view.setModel(new ChartModel(hmSpec, ChartModel.Palette.DEFAULT_LIGHT, "HM2", "HM2"));
        final MotionEvent up1 = MotionEvent.obtain(0, 20, MotionEvent.ACTION_UP, hx, hy, 0);
        assertTrue(view.onTouchEvent(up1));
        down1.recycle();
        up1.recycle();
        assertEquals(List.of(new ChartModel.Selection(0, 0)), hits);

        // Kind change mid-gesture cancels active gesture cleanly so follow-up ACTION_UP does not fire.
        hits.clear();
        final MotionEvent down2 = MotionEvent.obtain(0, 30, MotionEvent.ACTION_DOWN, hx, hy, 0);
        assertTrue(view.onTouchEvent(down2));
        final ChartModel.Spec tmSpec = ChartModel.Spec.decode(ChartTestFixtures.sampleSpec(ChartModel.Kind.TREEMAP));
        assertNotNull(tmSpec);
        view.setModel(new ChartModel(tmSpec, ChartModel.Palette.DEFAULT_DARK, "TM", "TM"));
        final MotionEvent up2 = MotionEvent.obtain(0, 40, MotionEvent.ACTION_UP, hx, hy, 0);
        view.onTouchEvent(up2);
        down2.recycle();
        up2.recycle();
        assertTrue("kind change must cancel active touch gesture", hits.isEmpty());

        // ACTION_CANCEL clears active touch even if listener became null in between.
        view.setModel(new ChartModel(hmSpec, ChartModel.Palette.DEFAULT_DARK, "HM3", "HM3"));
        final MotionEvent down3 = MotionEvent.obtain(0, 50, MotionEvent.ACTION_DOWN, hx, hy, 0);
        assertTrue(view.onTouchEvent(down3));
        view.setOnSelectListener(null);
        final MotionEvent cancel3 = MotionEvent.obtain(0, 55, MotionEvent.ACTION_CANCEL, hx, hy, 0);
        assertTrue(view.onTouchEvent(cancel3));
        view.setOnSelectListener(hits::add);
        final MotionEvent up3 = MotionEvent.obtain(0, 60, MotionEvent.ACTION_UP, hx, hy, 0);
        view.onTouchEvent(up3);
        down3.recycle();
        cancel3.recycle();
        up3.recycle();
        assertTrue("ACTION_CANCEL with null listener must clear active touch", hits.isEmpty());
    }

    @Test
    public void standaloneSetSpecAndSetSpecBytesConfigureModelAndSelection() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final ChartCanvasView view = new ChartCanvasView(ctx);
        view.layout(0, 0, 320, 180);

        final byte[] hmBytes = ChartTestFixtures.sampleSpec(ChartModel.Kind.HEATMAP);
        final ChartModel.Spec hmSpec = ChartModel.Spec.decode(hmBytes);
        assertNotNull(hmSpec);

        view.setSpec(hmSpec, ChartModel.Palette.DEFAULT_LIGHT, new ChartModel.Selection(0, 1));
        assertNotNull(view.getModel());
        assertEquals(hmSpec, view.getModel().spec);
        assertEquals(ChartModel.Palette.DEFAULT_LIGHT, view.getModel().palette);
        assertEquals(new ChartModel.Selection(0, 1), view.getModel().selected);

        view.setSpecBytes(hmBytes);
        assertNotNull(view.getModel());
        assertEquals(ChartModel.Kind.HEATMAP, view.getModel().spec.kind);
        assertEquals(ChartModel.Palette.DEFAULT_DARK, view.getModel().palette);

        // Malformed bytes clear model cleanly without throwing.
        final byte[] bad = hmBytes.clone();
        bad[4] ^= (byte) 0xFF;
        view.setSpecBytes(bad);
        assertEquals(null, view.getModel());
    }
}
