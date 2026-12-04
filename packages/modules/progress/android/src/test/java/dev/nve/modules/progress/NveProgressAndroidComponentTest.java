package dev.nve.modules.progress;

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
import dev.nve.modules.progress.generated.NveProgressTables;
import java.util.concurrent.atomic.AtomicLong;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public final class NveProgressAndroidComponentTest {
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

    @Test
    public void paintsDeterminateCountsDownIndeterminateAndTimerIntervalWithInjectableClock() {
        final Context context = RuntimeEnvironment.getApplication();
        final AtomicLong clock = new AtomicLong(1050L);
        final NveAndroidComponentRegistry registry = new NveAndroidComponentRegistry()
                .register(new NveProgressAndroidComponent(clock::get));
        final NveSceneRenderer renderer = new NveSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        final int teal = packRgba(20, 184, 166, 255);
        final int purple = packRgba(168, 85, 247, 255);

        final TestScene s = new TestScene(16, 1L, 1)
                .node(2, 1, 0f, 0f, 100f, 12f) // determinate 50% with tint
                .node(3, 1, 0f, 20f, 100f, 12f) // countsDown 25% -> 75% filled
                .node(4, 1, 0f, 40f, 100f, 12f) // indeterminate centered capsule
                .node(5, 1, 0f, 60f, 100f, 12f); // timer interval [1000, 1100] with inherited typography color
        s.table(NveTables.Typography.KEY, NveTables.Typography.WORDS, false)
                .set(1, NveTables.Typography.COLOR, purple);
        final PackedTable p = s.table(NveProgressTables.Progress.KEY, NveProgressTables.Progress.WORDS, false);
        p.set(2, NveProgressTables.Progress.VALUE, 50f)
                .set(2, NveProgressTables.Progress.TOTAL, 100f)
                .set(2, NveProgressTables.Progress.TINT, teal);
        p.set(3, NveProgressTables.Progress.VALUE, 25f)
                .set(3, NveProgressTables.Progress.TOTAL, 100f)
                .set(3, NveProgressTables.Progress.COUNTS_DOWN, true)
                .set(3, NveProgressTables.Progress.TINT, teal);
        p.set(4, NveProgressTables.Progress.INDETERMINATE, true)
                .set(4, NveProgressTables.Progress.TINT, teal);
        p.set(5, NveProgressTables.Progress.TIMER_START_S, 1000L)
                .set(5, NveProgressTables.Progress.TIMER_END_S, 1100L);
        s.primary(2, 1).primary(3, 1).primary(4, 1).primary(5, 1);

        renderer.apply(s.reader(), host);

        // Determinate 50%
        final View v2 = renderer.viewOf(s.id(2));
        assertTrue(v2 instanceof NveAndroidPaintView);
        final Bitmap b2 = drawBitmap(v2, 100, 12);
        assertEquals(Color.argb(255, 20, 184, 166), b2.getPixel(25, 6));
        assertEquals(51, Color.alpha(b2.getPixel(75, 6)));

        // CountsDown 25% -> 75% filled
        final Bitmap b3 = drawBitmap(renderer.viewOf(s.id(3)), 100, 12);
        assertEquals(Color.argb(255, 20, 184, 166), b3.getPixel(65, 6));
        assertEquals(51, Color.alpha(b3.getPixel(90, 6)));

        // Indeterminate: track at x=10 and x=90, filled capsule at x=50
        final Bitmap b4 = drawBitmap(renderer.viewOf(s.id(4)), 100, 12);
        assertEquals(51, Color.alpha(b4.getPixel(10, 6)));
        assertEquals(Color.argb(255, 20, 184, 166), b4.getPixel(50, 6));
        assertEquals(51, Color.alpha(b4.getPixel(90, 6)));

        // Timer interval: at t=1050 (50%), left half purple, right half track; at t=1090 (90%), x=75 becomes purple
        final View v5 = renderer.viewOf(s.id(5));
        final Bitmap b5Mid = drawBitmap(v5, 100, 12);
        assertEquals(Color.argb(255, 168, 85, 247), b5Mid.getPixel(25, 6));
        assertEquals(51, Color.alpha(b5Mid.getPixel(75, 6)));

        clock.set(1090L);
        final Bitmap b5Late = drawBitmap(v5, 100, 12);
        assertEquals(Color.argb(255, 168, 85, 247), b5Late.getPixel(75, 6));
    }
}
