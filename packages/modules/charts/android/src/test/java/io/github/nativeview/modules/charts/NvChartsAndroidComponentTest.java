package io.github.nativeview.modules.charts;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.view.View;
import android.widget.FrameLayout;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvAndroidPaintView;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestResourceHost;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.modules.charts.generated.NvChartsTables;
import java.nio.ByteBuffer;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public final class NvChartsAndroidComponentTest {
    private static final Key64 FOREIGN_KIND = Key64.of("nv.res.foreign");

    private static Bitmap drawBitmap(View v, int w, int h) {
        v.measure(
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
        v.layout(0, 0, w, h);
        final Bitmap bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        v.draw(new Canvas(bmp));
        return bmp;
    }

    @Test
    public void rendererDispatchesAllSevenKindsWithPlotPixelsAndHandlesDirtyPaletteDetachAndFullSync() {
        final Context context = RuntimeEnvironment.getApplication();
        final NvChartsAndroidComponent comp = new NvChartsAndroidComponent();
        final NvAndroidComponentRegistry registry = new NvAndroidComponentRegistry().register(comp);
        final NvSceneRenderer renderer = new NvSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        final ChartModel.Kind[] kinds = ChartModel.Kind.values();
        final int bgRgba = ChartTestFixtures.packRgba(18, 18, 22, 255);
        final int s0Rgba = ChartTestFixtures.packRgba(56, 189, 248, 255);
        final int s1Rgba = ChartTestFixtures.packRgba(249, 115, 22, 255);
        final int bgArgb = Rgba.toArgb(bgRgba);
        final int s0Argb = Rgba.toArgb(s0Rgba);
        final int s1Argb = Rgba.toArgb(s1Rgba);

        final TestScene s1 = new TestScene(16, 1L, 1);
        final PackedTable chartTbl = s1.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS, false);
        final int palResId = 99;
        host.put(palResId, NvChartsTables.Chart.PALETTE_RESOURCE_KIND,
                ByteBuffer.wrap(ChartTestFixtures.palette(bgRgba, s0Rgba, s1Rgba)));

        final ChartModel.Spec[] decodedSpecs = new ChartModel.Spec[kinds.length];
        for (int i = 0; i < kinds.length; i++) {
            final int node = 2 + i;
            final int specId = 10 + i;
            final byte[] raw = ChartTestFixtures.sampleSpec(kinds[i]);
            decodedSpecs[i] = ChartModel.Spec.decode(raw);
            host.put(specId, NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(raw));
            s1.node(node, 1, 0f, i * 100f, 200f, 90f);
            chartTbl.set(node, NvChartsTables.Chart.SPEC, specId)
                    .set(node, NvChartsTables.Chart.PALETTE, palResId)
                    .set(node, NvChartsTables.Chart.TITLE, kinds[i].name());
            s1.primary(node, 0);
        }
        renderer.apply(s1.reader(), host);
        assertEquals(kinds.length, comp.paletteIndexSizeForTest(palResId));

        final int surfaceArgb = Rgba.toArgb(ChartTestFixtures.DEFAULT_SURFACE_RGBA);
        for (int i = 0; i < kinds.length; i++) {
            final View v = renderer.viewOf(s1.id(2 + i));
            assertTrue("kind " + kinds[i] + " uses NvAndroidPaintView", v instanceof NvAndroidPaintView);
            final Bitmap bmp = drawBitmap(v, 200, 90);
            assertEquals("bg pixel matches palette for " + kinds[i], bgArgb, bmp.getPixel(10, 1));
            final ChartLayout.Rect plot = ChartLayout.computePlotRect(decodedSpecs[i], 200f, 90f, 1f);
            final int nonBg = ChartTestFixtures.countPlotPixels(bmp, plot, bgArgb, 0);
            final int expectedS0;
            final int tol;
            if (kinds[i] == ChartModel.Kind.TREEMAP) {
                expectedS0 = ChartTestFixtures.blendOver(surfaceArgb, s0Argb, 0.22f);
                tol = 2;
            } else if (kinds[i] == ChartModel.Kind.HEATMAP) {
                expectedS0 = ChartTestFixtures.blendOver(bgArgb, s0Argb, 0.28f);
                tol = 2;
            } else {
                expectedS0 = s0Argb;
                tol = 0;
            }
            final int s0Px = ChartTestFixtures.countPlotPixels(bmp, plot, bgArgb, expectedS0, tol);
            assertTrue("kind " + kinds[i] + " non-bg plot pixels (" + nonBg + ")", nonBg > 40);
            assertTrue("kind " + kinds[i] + " painted series0/tile/cell pixels (" + s0Px + ")", s0Px > 20);
            if (kinds[i] == ChartModel.Kind.STACKED_BAR || kinds[i] == ChartModel.Kind.TREEMAP) {
                final int expectedS1 = kinds[i] == ChartModel.Kind.TREEMAP
                        ? ChartTestFixtures.blendOver(surfaceArgb, s1Argb, 0.22f)
                        : s1Argb;
                final int s1Px = ChartTestFixtures.countPlotPixels(bmp, plot, bgArgb, expectedS1, tol);
                assertTrue("kind " + kinds[i] + " painted series1 pixels (" + s1Px + ")", s1Px > 20);
            }
        }

        // Dirty palette resource alone updates background & series color without dirtying the node row.
        final int bg2Rgba = ChartTestFixtures.packRgba(250, 250, 250, 255);
        final int s0AltRgba = ChartTestFixtures.packRgba(16, 185, 129, 255);
        final byte[] pal2 = ChartTestFixtures.palette(bg2Rgba, s0AltRgba, s1Rgba);
        host.put(palResId, NvChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(pal2));
        final TestScene s2 = new TestScene(16, 2L, 1);
        final PackedTable t2 = s2.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS, false);
        for (int i = 0; i < kinds.length; i++) {
            final int node = 2 + i;
            s2.node(node, 1, 0f, i * 100f, 200f, 90f);
            t2.set(node, NvChartsTables.Chart.SPEC, 10 + i)
                    .set(node, NvChartsTables.Chart.PALETTE, palResId);
            s2.primary(node, 0);
        }
        s2.setDirty(new int[0]);
        s2.getDirtyResources().add(palResId);
        renderer.apply(s2.reader(), host);
        final Bitmap updated = drawBitmap(renderer.viewOf(s2.id(2)), 200, 90);
        assertEquals(Rgba.toArgb(bg2Rgba), updated.getPixel(10, 1));
        final ChartLayout.Rect barPlot = ChartLayout.computePlotRect(decodedSpecs[0], 200f, 90f, 1f);
        assertTrue(ChartTestFixtures.countPlotPixels(updated, barPlot, Rgba.toArgb(bg2Rgba), Rgba.toArgb(s0AltRgba)) > 20);

        // Same frame: BOTH row dirty AND dirty palette resource -> palette read only ONCE for node 2 (paletteBoundPass).
        final int bg3Rgba = ChartTestFixtures.packRgba(30, 30, 40, 255);
        final byte[] pal3 = ChartTestFixtures.palette(bg3Rgba, s0Rgba, s1Rgba);
        host.put(palResId, NvChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(pal3));
        host.calls.clear();
        final TestScene s3 = new TestScene(16, 3L, 1);
        final PackedTable t3 = s3.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS, false);
        for (int i = 0; i < kinds.length; i++) {
            final int node = 2 + i;
            s3.node(node, 1, 0f, i * 100f, 200f, 90f);
            t3.set(node, NvChartsTables.Chart.SPEC, 10 + i)
                    .set(node, NvChartsTables.Chart.PALETTE, palResId)
                    .set(node, NvChartsTables.Chart.TITLE, "updated-" + i);
            s3.primary(node, 0);
        }
        s3.setDirty(new int[] {2});
        s3.getDirtyResources().add(palResId);
        renderer.apply(s3.reader(), host);
        long palReads = host.calls.stream().filter(id -> id == palResId).count();
        // Exactly 1 read per active chart node (7 total: 1 in bindRow for node 2, 6 in secondary pass — never 8!).
        assertEquals(kinds.length, palReads);

        // Detach node 2 -> pruned from palette index; foreign spec clears rendering on node 3.
        final TestScene s4 = new TestScene(16, 4L, 1);
        final PackedTable t4 = s4.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS, false);
        s4.node(2, 1, 0f, 0f, 200f, 90f);
        for (int i = 1; i < kinds.length; i++) {
            final int node = 2 + i;
            s4.node(node, 1, 0f, i * 100f, 200f, 90f);
            t4.set(node, NvChartsTables.Chart.SPEC, 10 + i)
                    .set(node, NvChartsTables.Chart.PALETTE, palResId);
            s4.primary(node, 0);
        }
        t4.detachedOwners(s4.id(2));
        s4.setDirty(new int[0]);
        host.put(11, FOREIGN_KIND, ByteBuffer.wrap(ChartTestFixtures.sampleSpec(ChartModel.Kind.BAR)));
        s4.getDirtyResources().add(11);
        renderer.apply(s4.reader(), host);
        assertEquals(kinds.length - 1, comp.paletteIndexSizeForTest(palResId));
        assertEquals(0, drawBitmap(renderer.viewOf(s4.id(3)), 200, 90).getPixel(10, 1));

        // Frame gap (fullSync) drops all removed charts and prunes secondary palette index completely.
        final TestScene s5 = new TestScene(16, 10L, 1);
        s5.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS, false);
        renderer.apply(s5.reader(), host);
        assertEquals(0, comp.paletteIndexSizeForTest(palResId));
    }

    @Test
    public void rendersHorizontalLog10AndReversedAxisChartsAndScalesDprLayout() {
        final Context context = RuntimeEnvironment.getApplication();
        final NvAndroidComponentRegistry registry =
                new NvAndroidComponentRegistry().register(new NvChartsAndroidComponent());
        final NvSceneRenderer renderer = new NvSceneRenderer(context, new FrameLayout(context), 2f, registry);
        final TestResourceHost host = new TestResourceHost();

        final int bgRgba = ChartTestFixtures.packRgba(15, 23, 42, 255);
        final int s0Rgba = ChartTestFixtures.packRgba(56, 189, 248, 255);
        final int s1Rgba = ChartTestFixtures.packRgba(244, 63, 94, 255);
        host.put(1, NvChartsTables.Chart.PALETTE_RESOURCE_KIND,
                ByteBuffer.wrap(ChartTestFixtures.palette(bgRgba, s0Rgba, s1Rgba)));

        final byte[] logBytes = ChartTestFixtures.barSpec(
                ChartModel.FLAG_SHOW_AXES | ChartModel.FLAG_SHOW_GRID,
                ChartModel.AxisScale.LOG10,
                0f, 0f,
                -10f, 0f, 10f, 100f);
        final byte[] horizBytes = ChartTestFixtures.barSpec(
                ChartModel.FLAG_SHOW_AXES | ChartModel.FLAG_HORIZONTAL,
                ChartModel.AxisScale.LINEAR,
                0f, 0f,
                25f, 75f);
        final byte[] reversedBytes = ChartTestFixtures.barSpec(
                ChartModel.FLAG_SHOW_AXES | ChartModel.FLAG_HAS_Y_MIN | ChartModel.FLAG_HAS_Y_MAX,
                ChartModel.AxisScale.LINEAR,
                100f, 20f,
                50f, 80f);
        final byte[] equalBoundsBytes = ChartTestFixtures.barSpec(
                ChartModel.FLAG_SHOW_AXES | ChartModel.FLAG_HAS_Y_MIN | ChartModel.FLAG_HAS_Y_MAX,
                ChartModel.AxisScale.LINEAR,
                40f, 40f,
                40f, 40f);

        // Layout invariants: Log10 skips y <= 0, reversed yMin/yMax swaps cleanly, equal bounds expand without NaN, DPR scales.
        final ChartModel.Spec logSpec = ChartModel.Spec.decode(logBytes);
        final ChartLayout.Rect plot1x = ChartLayout.computePlotRect(logSpec, 300f, 150f, 1f);
        final ChartLayout.Axis logAxis = ChartLayout.computeValueAxis(logSpec, 5);
        final var logBars = ChartLayout.computeBars(logSpec, plot1x, logAxis, 1f);
        assertEquals("Log10 must skip y <= 0 bars (-10, 0)", 2, logBars.size());
        assertTrue(logBars.get(0).value > 0f && logBars.get(1).value > 0f);

        final ChartLayout.Axis revAxis = ChartLayout.computeValueAxis(ChartModel.Spec.decode(reversedBytes), 5);
        assertEquals(20f, revAxis.min, 1e-4f);
        assertEquals(100f, revAxis.max, 1e-4f);

        final ChartLayout.Axis eqAxis = ChartLayout.computeValueAxis(ChartModel.Spec.decode(equalBoundsBytes), 5);
        assertTrue("equal forced bounds expand cleanly: " + eqAxis.min + ".." + eqAxis.max,
                Float.isFinite(eqAxis.min) && Float.isFinite(eqAxis.max) && eqAxis.max > eqAxis.min);

        // Forced yMax < data_min without forced yMin swaps BEFORE clamping lo > 0 -> 0 (Rust axes.rs parity).
        final byte[] maxBelowData = ChartTestFixtures.barSpec(
                ChartModel.FLAG_SHOW_AXES | ChartModel.FLAG_HAS_Y_MAX,
                ChartModel.AxisScale.LINEAR,
                0f, 20f,
                50f, 80f);
        final ChartLayout.Axis swappedAxis = ChartLayout.computeValueAxis(ChartModel.Spec.decode(maxBelowData), 5);
        assertEquals(0f, swappedAxis.min, 1e-4f);
        assertTrue(swappedAxis.max >= 50f);

        // DPR scaling: at 3x DPR, bar padding and heatmap gaps scale proportionally.
        final ChartLayout.Rect plot3x = ChartLayout.computePlotRect(logSpec, 900f, 450f, 3f);
        final var bars3x = ChartLayout.computeBars(logSpec, plot3x, logAxis, 3f);
        assertEquals(2, bars3x.size());
        assertTrue("3x DPR bar width scales with density", bars3x.get(0).rect.w > logBars.get(0).rect.w * 2.5f);

        final ChartModel.Spec hmSpec = ChartModel.Spec.decode(ChartTestFixtures.sampleSpec(ChartModel.Kind.HEATMAP));
        final var hm1 = ChartLayout.computeHeatmap(hmSpec, new ChartLayout.Rect(0f, 0f, 100f, 100f), 1f);
        final var hm3 = ChartLayout.computeHeatmap(hmSpec, new ChartLayout.Rect(0f, 0f, 300f, 300f), 3f);
        assertEquals(hm1.get(0).rect.w * 3f, hm3.get(0).rect.w, 1e-3f);

        // End-to-end render of horizontal + log10 charts at 2x DPR produces series0 pixels in plot rect.
        host.put(10, NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(logBytes));
        host.put(11, NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(horizBytes));
        final TestScene s = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 200f, 100f)
                .node(3, 1, 0f, 110f, 200f, 100f);
        final PackedTable tbl = s.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS, false);
        tbl.set(2, NvChartsTables.Chart.SPEC, 10).set(2, NvChartsTables.Chart.PALETTE, 1);
        tbl.set(3, NvChartsTables.Chart.SPEC, 11).set(3, NvChartsTables.Chart.PALETTE, 1);
        s.primary(2, 0).primary(3, 0);
        renderer.apply(s.reader(), host);

        final Bitmap logBmp = drawBitmap(renderer.viewOf(s.id(2)), 400, 200);
        final ChartLayout.Rect logPlot2x = ChartLayout.computePlotRect(logSpec, 400f, 200f, 2f);
        assertTrue(ChartTestFixtures.countPlotPixels(logBmp, logPlot2x, Rgba.toArgb(bgRgba), Rgba.toArgb(s0Rgba)) > 40);

        final Bitmap horizBmp = drawBitmap(renderer.viewOf(s.id(3)), 400, 200);
        final ChartLayout.Rect horizPlot2x = ChartLayout.computePlotRect(ChartModel.Spec.decode(horizBytes), 400f, 200f, 2f);
        assertTrue(ChartTestFixtures.countPlotPixels(horizBmp, horizPlot2x, Rgba.toArgb(bgRgba), Rgba.toArgb(s0Rgba)) > 40);
    }

    @Test
    public void selectionOnlyUpdateRepaintsFocusBorderWithoutRedecodingSpecOrPalette() {
        final Context context = RuntimeEnvironment.getApplication();
        final NvChartsAndroidComponent comp = new NvChartsAndroidComponent();
        final NvAndroidComponentRegistry registry = new NvAndroidComponentRegistry().register(comp);
        final NvSceneRenderer renderer = new NvSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        final int bgRgba = ChartTestFixtures.packRgba(18, 18, 22, 255);
        final int s0Rgba = ChartTestFixtures.packRgba(56, 189, 248, 255);
        final int s1Rgba = ChartTestFixtures.packRgba(249, 115, 22, 255);
        final int focusRgba = ChartTestFixtures.packRgba(255, 220, 0, 255);
        final int bgArgb = Rgba.toArgb(bgRgba);
        final int focusArgb = Rgba.toArgb(focusRgba);

        final byte[] tmBytes = ChartTestFixtures.sampleSpec(ChartModel.Kind.TREEMAP);
        final byte[] hmBytes = ChartTestFixtures.sampleSpec(ChartModel.Kind.HEATMAP);
        final ChartModel.Spec tmSpec = ChartModel.Spec.decode(tmBytes);
        final ChartModel.Spec hmSpec = ChartModel.Spec.decode(hmBytes);
        host.put(10, NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(tmBytes));
        host.put(11, NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(hmBytes));
        host.put(99, NvChartsTables.Chart.PALETTE_RESOURCE_KIND,
                ByteBuffer.wrap(ChartTestFixtures.palette(bgRgba, s0Rgba, s1Rgba, focusRgba)));

        // Frame 1: unselected
        final TestScene s1 = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 200f, 100f)
                .node(3, 1, 0f, 110f, 200f, 100f);
        final PackedTable t1 = s1.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS, false);
        t1.set(2, NvChartsTables.Chart.SPEC, 10).set(2, NvChartsTables.Chart.PALETTE, 99);
        t1.set(3, NvChartsTables.Chart.SPEC, 11).set(3, NvChartsTables.Chart.PALETTE, 99);
        s1.primary(2, 0).primary(3, 0);
        renderer.apply(s1.reader(), host);

        final ChartModel tmModelBefore = comp.modelForTest(s1.id(2));
        final ChartModel hmModelBefore = comp.modelForTest(s1.id(3));
        assertNotNull(tmModelBefore);
        assertNotNull(hmModelBefore);
        assertNull(tmModelBefore.selected);
        assertNull(hmModelBefore.selected);

        final ChartLayout.Rect tmPlot = ChartLayout.computePlotRect(tmSpec, 200f, 100f, 1f);
        final ChartLayout.Rect hmPlot = ChartLayout.computePlotRect(hmSpec, 200f, 100f, 1f);
        assertEquals(0, ChartTestFixtures.countPlotPixels(drawBitmap(renderer.viewOf(s1.id(2)), 200, 100), tmPlot, bgArgb, focusArgb));
        assertEquals(0, ChartTestFixtures.countPlotPixels(drawBitmap(renderer.viewOf(s1.id(3)), 200, 100), hmPlot, bgArgb, focusArgb));

        // Frame 2: selection-only change -> ZERO resource reads, SAME Spec & Palette instances, focus border painted!
        host.calls.clear();
        final TestScene s2 = new TestScene(8, 2L, 1)
                .node(2, 1, 0f, 0f, 200f, 100f)
                .node(3, 1, 0f, 110f, 200f, 100f);
        final PackedTable t2 = s2.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS, false);
        t2.set(2, NvChartsTables.Chart.SPEC, 10)
                .set(2, NvChartsTables.Chart.PALETTE, 99)
                .set(2, NvChartsTables.Chart.SELECTED_GROUP, 0)
                .set(2, NvChartsTables.Chart.SELECTED_ITEM, 1);
        t2.set(3, NvChartsTables.Chart.SPEC, 11)
                .set(3, NvChartsTables.Chart.PALETTE, 99)
                .set(3, NvChartsTables.Chart.SELECTED_GROUP, 0)
                .set(3, NvChartsTables.Chart.SELECTED_ITEM, 0);
        s2.primary(2, 0).primary(3, 0);
        s2.setDirty(new int[] {2, 3});
        renderer.apply(s2.reader(), host);

        assertTrue("selection-only update must not re-fetch resources: " + host.calls, host.calls.isEmpty());
        final ChartModel tmModelAfter = comp.modelForTest(s2.id(2));
        final ChartModel hmModelAfter = comp.modelForTest(s2.id(3));
        assertSame("treemap spec must not be re-decoded on selection change", tmModelBefore.spec, tmModelAfter.spec);
        assertSame("treemap palette must not be re-decoded on selection change", tmModelBefore.palette, tmModelAfter.palette);
        assertSame("heatmap spec must not be re-decoded on selection change", hmModelBefore.spec, hmModelAfter.spec);
        assertSame("heatmap palette must not be re-decoded on selection change", hmModelBefore.palette, hmModelAfter.palette);
        assertEquals(new ChartModel.Selection(0, 1), tmModelAfter.selected);
        assertEquals(new ChartModel.Selection(0, 0), hmModelAfter.selected);

        final int tmFocusPx = ChartTestFixtures.countPlotPixels(
                drawBitmap(renderer.viewOf(s2.id(2)), 200, 100), tmPlot, bgArgb, focusArgb);
        final int hmFocusPx = ChartTestFixtures.countPlotPixels(
                drawBitmap(renderer.viewOf(s2.id(3)), 200, 100), hmPlot, bgArgb, focusArgb);
        assertTrue("selected treemap tile must paint focus border pixels (" + tmFocusPx + ")", tmFocusPx > 20);
        assertTrue("selected heatmap cell must paint focus border pixels (" + hmFocusPx + ")", hmFocusPx > 20);

        // Frame 3: clearing selection repaints without focus border and still performs zero re-decodes
        host.calls.clear();
        final TestScene s3 = new TestScene(8, 3L, 1)
                .node(2, 1, 0f, 0f, 200f, 100f)
                .node(3, 1, 0f, 110f, 200f, 100f);
        final PackedTable t3 = s3.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS, false);
        t3.set(2, NvChartsTables.Chart.SPEC, 10).set(2, NvChartsTables.Chart.PALETTE, 99);
        t3.set(3, NvChartsTables.Chart.SPEC, 11).set(3, NvChartsTables.Chart.PALETTE, 99);
        s3.primary(2, 0).primary(3, 0);
        s3.setDirty(new int[] {2, 3});
        renderer.apply(s3.reader(), host);

        assertTrue(host.calls.isEmpty());
        assertSame(tmModelBefore.spec, comp.modelForTest(s3.id(2)).spec);
        assertNull(comp.modelForTest(s3.id(2)).selected);
        assertEquals(0, ChartTestFixtures.countPlotPixels(
                drawBitmap(renderer.viewOf(s3.id(2)), 200, 100), tmPlot, bgArgb, focusArgb));
        assertEquals(0, ChartTestFixtures.countPlotPixels(
                drawBitmap(renderer.viewOf(s3.id(3)), 200, 100), hmPlot, bgArgb, focusArgb));
    }

    @Test
    public void matchesCanonical160x96CrossHostChartParityMatrix() {
        final Context context = RuntimeEnvironment.getApplication();
        final NvChartsAndroidComponent comp = new NvChartsAndroidComponent();
        final NvSceneRenderer renderer = new NvSceneRenderer(
                context, new FrameLayout(context), 1f, new NvAndroidComponentRegistry().register(comp));
        final TestResourceHost host = new TestResourceHost();
        final String[] names = {"stacked_bar", "area", "heatmap"};
        final byte[][] specs = {
            ChartTestFixtures.canonicalStackedBarSpec(),
            ChartTestFixtures.canonicalAreaSpec(),
            ChartTestFixtures.canonicalHeatmapSpec(),
        };
        host.put(99, NvChartsTables.Chart.PALETTE_RESOURCE_KIND,
                ByteBuffer.wrap(ChartTestFixtures.canonicalDarkPaletteBytes()));
        final TestScene s = new TestScene(8, 1L, 1);
        final PackedTable tbl = s.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS, false);
        for (int i = 0; i < names.length; i++) {
            final int node = 2 + i;
            host.put(10 + i, NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(specs[i]));
            s.node(node, 1, 0f, i * 100f, ChartTestFixtures.PARITY_WIDTH, ChartTestFixtures.PARITY_HEIGHT);
            tbl.set(node, NvChartsTables.Chart.SPEC, 10 + i).set(node, NvChartsTables.Chart.PALETTE, 99);
            s.primary(node, 0);
        }
        renderer.apply(s.reader(), host);
        for (int i = 0; i < names.length; i++) {
            final Bitmap bmp = drawBitmap(
                    renderer.viewOf(s.id(2 + i)),
                    ChartTestFixtures.PARITY_WIDTH,
                    ChartTestFixtures.PARITY_HEIGHT);
            ChartTestFixtures.verifyCanonicalChartParity(names[i], bmp);
        }
    }
}
