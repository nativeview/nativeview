package dev.nve.modules.gauge;

import static org.junit.Assert.assertEquals;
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
    public void paintsCircularArcValueTextAndLinearBarWithTintAndInheritedColor() {
        final Context context = RuntimeEnvironment.getApplication();
        final NveAndroidComponentRegistry registry =
                new NveAndroidComponentRegistry().register(new NveGaugeAndroidComponent());
        final NveSceneRenderer renderer = new NveSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        final int inheritedBlue = packRgba(16, 120, 240, 255);
        final int customOrange = packRgba(249, 115, 22, 255);

        final TestScene s = new TestScene(16, 1L, 1)
                .node(2, 1, 0f, 0f, 80f, 80f) // circular with inherited typography color + valueText
                .node(3, 1, 0f, 90f, 100f, 16f); // linear with explicit tint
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
        s.primary(2, 1).primary(3, 1);

        renderer.apply(s.reader(), host);

        final View circView = renderer.viewOf(s.id(2));
        final View linView = renderer.viewOf(s.id(3));
        assertTrue(circView instanceof NveAndroidPaintView);
        assertTrue(linView instanceof NveAndroidPaintView);

        final Bitmap circBmp = drawBitmap(circView, 80, 80);
        // Top of ring (40, 6) should be filled with inheritedBlue.
        assertEquals(Color.argb(255, 16, 120, 240), circBmp.getPixel(40, 6));
        assertTrue("circular gauge renders non-empty ring and text", countNonZeroPixels(circBmp) > 500);

        final Bitmap linBmp = drawBitmap(linView, 100, 16);
        // Left half filled with customOrange; right half track with reduced alpha.
        assertEquals(Color.argb(255, 249, 115, 22), linBmp.getPixel(25, 8));
        final int rightTrack = linBmp.getPixel(75, 8);
        assertEquals(51, Color.alpha(rightTrack));
    }
}
