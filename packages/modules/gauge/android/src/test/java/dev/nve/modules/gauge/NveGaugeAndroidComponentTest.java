package dev.nve.modules.gauge;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.view.View;
import android.widget.FrameLayout;
import dev.nve.android.NveAndroidComponentRegistry;
import dev.nve.android.NveAndroidPaintView;
import dev.nve.android.NveSceneRenderer;
import dev.nve.android.TestResourceHost;
import dev.nve.android.TestScene;
import dev.nve.host.PackedTable;
import dev.nve.host.generated.NveTables;
import dev.nve.modules.gauge.generated.NveGaugeTables;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public final class NveGaugeAndroidComponentTest {
    private static int packRgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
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

    private static int countNonZeroPixels(Bitmap bmp) {
        int count = 0;
        for (int y = 0; y < bmp.getHeight(); y++) {
            for (int x = 0; x < bmp.getWidth(); x++) {
                if ((bmp.getPixel(x, y) >>> 24) != 0) count++;
            }
        }
        return count;
    }

    @Test
    public void paintsAllFourStylesTypographyDeltaDetachAndFullSyncPruning() {
        final Context context = RuntimeEnvironment.getApplication();
        final NveAndroidComponentRegistry registry =
                new NveAndroidComponentRegistry().register(new NveGaugeAndroidComponent());
        final NveSceneRenderer renderer = new NveSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        final int inheritedBlue = packRgba(16, 120, 240, 255);
        final int inheritedGreen = packRgba(16, 185, 129, 255);
        final int customOrange = packRgba(249, 115, 22, 255);

        final TestScene s = new TestScene(16, 1L, 1)
                .node(2, 1, 0f, 0f, 80f, 80f) // CIRCULAR + inherited color + valueText
                .node(3, 1, 0f, 90f, 100f, 16f) // LINEAR + explicit tint
                .node(4, 1, 90f, 0f, 80f, 80f) // CIRCULAR_CAPACITY + inherited color
                .node(5, 1, 90f, 90f, 100f, 16f); // LINEAR_CAPACITY + explicit tint
        final PackedTable typo = s.table(NveTables.Typography.KEY, NveTables.Typography.WORDS, false);
        typo.set(1, NveTables.Typography.COLOR, inheritedBlue);
        final PackedTable gauge = s.table(NveGaugeTables.Gauge.KEY, NveGaugeTables.Gauge.WORDS, false);
        gauge.set(2, NveGaugeTables.Gauge.VALUE, 75f)
                .set(2, NveGaugeTables.Gauge.MIN, 0f)
                .set(2, NveGaugeTables.Gauge.MAX, 100f)
                .set(2, NveGaugeTables.Gauge.STYLE, NveGaugeTables.Values.GaugeStyle.CIRCULAR)
                .set(2, NveGaugeTables.Gauge.VALUE_TEXT, "75%");
        gauge.set(3, NveGaugeTables.Gauge.VALUE, 50f)
                .set(3, NveGaugeTables.Gauge.MIN, 0f)
                .set(3, NveGaugeTables.Gauge.MAX, 100f)
                .set(3, NveGaugeTables.Gauge.STYLE, NveGaugeTables.Values.GaugeStyle.LINEAR)
                .set(3, NveGaugeTables.Gauge.TINT, customOrange);
        gauge.set(4, NveGaugeTables.Gauge.VALUE, 60f)
                .set(4, NveGaugeTables.Gauge.MIN, 0f)
                .set(4, NveGaugeTables.Gauge.MAX, 100f)
                .set(4, NveGaugeTables.Gauge.STYLE, NveGaugeTables.Values.GaugeStyle.CIRCULAR_CAPACITY)
                .set(4, NveGaugeTables.Gauge.VALUE_TEXT, "60%");
        gauge.set(5, NveGaugeTables.Gauge.VALUE, 40f)
                .set(5, NveGaugeTables.Gauge.MIN, 0f)
                .set(5, NveGaugeTables.Gauge.MAX, 100f)
                .set(5, NveGaugeTables.Gauge.STYLE, NveGaugeTables.Values.GaugeStyle.LINEAR_CAPACITY)
                .set(5, NveGaugeTables.Gauge.TINT, customOrange);
        s.primary(2, 1).primary(3, 1).primary(4, 1).primary(5, 1);

        renderer.apply(s.reader(), host);

        final Bitmap circBmp = drawBitmap(renderer.viewOf(s.id(2)), 80, 80);
        assertEquals(Color.argb(255, 16, 120, 240), circBmp.getPixel(40, 6));
        assertTrue(countNonZeroPixels(circBmp) > 500);

        final Bitmap linBmp = drawBitmap(renderer.viewOf(s.id(3)), 100, 16);
        assertEquals(Color.argb(255, 249, 115, 22), linBmp.getPixel(25, 8));
        assertEquals(51, Color.alpha(linBmp.getPixel(75, 8)));

        final Bitmap circCapBmp = drawBitmap(renderer.viewOf(s.id(4)), 80, 80);
        assertEquals(Color.argb(255, 16, 120, 240), circCapBmp.getPixel(40, 6));
        assertTrue(countNonZeroPixels(circCapBmp) > 500);

        final Bitmap linCapBmp = drawBitmap(renderer.viewOf(s.id(5)), 100, 16);
        assertEquals(Color.argb(255, 249, 115, 22), linCapBmp.getPixel(20, 8));
        assertEquals(51, Color.alpha(linCapBmp.getPixel(80, 8)));

        // Frame 2: ancestor-only Typography delta updates clean node 4 + detach node 2 drops its paint view.
        final TestScene s2 = new TestScene(16, 2L, 1)
                .node(2, 1, 0f, 0f, 80f, 80f)
                .node(4, 1, 90f, 0f, 80f, 80f);
        s2.table(NveTables.Typography.KEY, NveTables.Typography.WORDS, false)
                .set(1, NveTables.Typography.COLOR, inheritedGreen)
                .dirtyOwners(s2.id(1));
        final PackedTable g2 = s2.table(NveGaugeTables.Gauge.KEY, NveGaugeTables.Gauge.WORDS, false);
        g2.set(4, NveGaugeTables.Gauge.VALUE, 60f)
                .set(4, NveGaugeTables.Gauge.MIN, 0f)
                .set(4, NveGaugeTables.Gauge.MAX, 100f)
                .set(4, NveGaugeTables.Gauge.STYLE, NveGaugeTables.Values.GaugeStyle.CIRCULAR_CAPACITY)
                .detachedOwners(s2.id(2));
        s2.primary(4, 1);
        s2.setDirty(new int[0]);
        renderer.apply(s2.reader(), host);

        assertFalse("detached node 2 no longer uses NveAndroidPaintView",
                renderer.viewOf(s2.id(2)) instanceof NveAndroidPaintView);
        assertEquals(Color.argb(255, 16, 185, 129), drawBitmap(renderer.viewOf(s2.id(4)), 80, 80).getPixel(40, 6));

        // Frame gap (fullSync): removing node 4 prunes stale entries cleanly.
        final TestScene s3 = new TestScene(16, 10L, 1);
        s3.table(NveGaugeTables.Gauge.KEY, NveGaugeTables.Gauge.WORDS, false);
        renderer.apply(s3.reader(), host);
        assertEquals(null, renderer.viewOf(s2.id(4)));
    }
}
