package dev.nve.modules.charts;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.view.View;
import android.widget.FrameLayout;
import dev.nve.android.NveAndroidComponentRegistry;
import dev.nve.android.NveAndroidPaintView;
import dev.nve.android.NveSceneRenderer;
import dev.nve.android.TestResourceHost;
import dev.nve.android.TestScene;
import dev.nve.host.Key64;
import dev.nve.host.PackedTable;
import dev.nve.host.Xxh64;
import dev.nve.modules.charts.generated.NveChartSpec;
import dev.nve.modules.charts.generated.NveChartsTables;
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
import org.robolectric.annotation.GraphicsMode;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public final class NveChartsAndroidComponentTest {
    private static final Key64 FOREIGN_KIND = Key64.of("nve.res.foreign");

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

    private static byte[] buildSpec(ChartModel.Kind kind) {
        final List<Integer> ops = new ArrayList<>();
        int count = 0;
        if (kind == ChartModel.Kind.TREEMAP) {
            ops.add(NveChartSpec.OP_TREEMAP_GROUP); ops.add(0); ops.add(0); ops.add(0); appendStr(ops, "Core"); count++;
            ops.add(NveChartSpec.OP_TREEMAP_TILE); ops.add(0); ops.add(f(25f)); ops.add(1); ops.add(0); appendStr(ops, "charts"); appendStr(ops, "L2"); count++;
        } else if (kind == ChartModel.Kind.HEATMAP) {
            ops.add(NveChartSpec.OP_HEATMAP_CELL); ops.add(0); ops.add(0); ops.add(f(2f)); ops.add(1); ops.add(0); appendStr(ops, "L2"); count++;
        } else {
            ops.add(NveChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(0); appendStr(ops, "Q1"); count++;
            ops.add(NveChartSpec.OP_AXIS_LABEL); ops.add(ChartModel.AXIS_X); ops.add(1); appendStr(ops, "Q2"); count++;
            ops.add(NveChartSpec.OP_SERIES_META); ops.add(0); ops.add(0); ops.add(ChartModel.SERIES_FLAG_AREA_FILL); appendStr(ops, "S0"); count++;
            ops.add(NveChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(0f)); ops.add(f(30f)); appendStr(ops, ""); count++;
            ops.add(NveChartSpec.OP_DATA_POINT); ops.add(0); ops.add(f(1f)); ops.add(f(80f)); appendStr(ops, ""); count++;
        }
        final int flags = ChartModel.FLAG_SHOW_AXES | ChartModel.FLAG_SHOW_GRID;
        final ByteBuffer buf = ByteBuffer.allocate((10 + ops.size()) * 4).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(0, count);
        buf.putInt(12, kind.wireValue);
        buf.putInt(16, flags);
        buf.putInt(28, ChartModel.TreemapWeighting.SQRT.wireValue);
        for (int i = 0; i < ops.size(); i++) buf.putInt(40 + i * 4, ops.get(i));
        final byte[] bytes = buf.array();
        final long hash = Xxh64.hash(bytes, 12, bytes.length - 12, 0L);
        buf.putInt(4, (int) hash);
        buf.putInt(8, (int) (hash >>> 32));
        return bytes;
    }

    private static byte[] buildPalette(int bgRgba) {
        final ByteBuffer buf = ByteBuffer.allocate(ChartModel.Palette.BYTE_COUNT).order(ByteOrder.LITTLE_ENDIAN);
        buf.putInt(0, bgRgba);
        for (int i = 1; i < ChartModel.Palette.WORD_COUNT; i++) {
            buf.putInt(i * 4, 0xFF38BDF8);
        }
        return buf.array();
    }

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
    public void rendererDispatchesAllSevenKindsAndHandlesDirtySpecPaletteAndForeignKind() {
        final Context context = RuntimeEnvironment.getApplication();
        final NveAndroidComponentRegistry registry =
                new NveAndroidComponentRegistry().register(new NveChartsAndroidComponent());
        final NveSceneRenderer renderer = new NveSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        final ChartModel.Kind[] kinds = ChartModel.Kind.values();
        final TestScene s1 = new TestScene(16, 1L, 1);
        final PackedTable chartTbl = s1.table(NveChartsTables.Chart.KEY, NveChartsTables.Chart.WORDS, false);
        final int palResId = 99;
        // Little-endian RGBA (18, 18, 22, 255) -> ARGB 0xFF121216
        host.put(palResId, NveChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(buildPalette(0xFF161212)));
        for (int i = 0; i < kinds.length; i++) {
            final int node = 2 + i;
            final int specId = 10 + i;
            host.put(specId, NveChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(buildSpec(kinds[i])));
            s1.node(node, 1, 0f, i * 100f, 200f, 90f);
            chartTbl.set(node, NveChartsTables.Chart.SPEC, specId)
                    .set(node, NveChartsTables.Chart.PALETTE, palResId)
                    .set(node, NveChartsTables.Chart.TITLE, kinds[i].name());
            s1.primary(node, 0);
        }
        renderer.apply(s1.reader(), host);

        for (int i = 0; i < kinds.length; i++) {
            final View v = renderer.viewOf(s1.id(2 + i));
            assertTrue("kind " + kinds[i] + " uses NveAndroidPaintView", v instanceof NveAndroidPaintView);
            final Bitmap bmp = drawBitmap(v, 200, 90);
            assertEquals("bg pixel matches palette for " + kinds[i], 0xFF121216, bmp.getPixel(1, 1));
        }

        // Dirty palette resource alone updates background without dirtying the node row.
        // Little-endian RGBA (250, 250, 250, 255) -> ARGB 0xFFFAFAFA
        host.put(palResId, NveChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(buildPalette(0xFFFAFAFA)));
        final TestScene s2 = new TestScene(16, 2L, 1);
        final PackedTable t2 = s2.table(NveChartsTables.Chart.KEY, NveChartsTables.Chart.WORDS, false);
        for (int i = 0; i < kinds.length; i++) {
            final int node = 2 + i;
            s2.node(node, 1, 0f, i * 100f, 200f, 90f);
            t2.set(node, NveChartsTables.Chart.SPEC, 10 + i)
                    .set(node, NveChartsTables.Chart.PALETTE, palResId);
            s2.primary(node, 0);
        }
        s2.setDirty(new int[0]);
        s2.getDirtyResources().add(palResId);
        renderer.apply(s2.reader(), host);
        final Bitmap updated = drawBitmap(renderer.viewOf(s2.id(2)), 200, 90);
        assertEquals(0xFFFAFAFA, updated.getPixel(1, 1));

        // Foreign spec kind clears rendering safely.
        host.put(10, FOREIGN_KIND, ByteBuffer.wrap(buildSpec(ChartModel.Kind.BAR)));
        final TestScene s3 = new TestScene(16, 3L, 1);
        final PackedTable t3 = s3.table(NveChartsTables.Chart.KEY, NveChartsTables.Chart.WORDS, false);
        for (int i = 0; i < kinds.length; i++) {
            final int node = 2 + i;
            s3.node(node, 1, 0f, i * 100f, 200f, 90f);
            t3.set(node, NveChartsTables.Chart.SPEC, 10 + i)
                    .set(node, NveChartsTables.Chart.PALETTE, palResId);
            s3.primary(node, 0);
        }
        s3.setDirty(new int[0]);
        s3.getDirtyResources().add(10);
        renderer.apply(s3.reader(), host);
        assertEquals(0, drawBitmap(renderer.viewOf(s3.id(2)), 200, 90).getPixel(1, 1));
    }
}
