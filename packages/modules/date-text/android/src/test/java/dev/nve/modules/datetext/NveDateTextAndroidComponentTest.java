package dev.nve.modules.datetext;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.view.View;
import android.widget.FrameLayout;
import dev.nve.android.NveAndroidComponentRegistry;
import dev.nve.android.NveAndroidPaintView;
import dev.nve.android.NveSceneRenderer;
import dev.nve.android.TestResourceHost;
import dev.nve.android.TestScene;
import dev.nve.host.PackedTable;
import dev.nve.host.generated.NveTables;
import dev.nve.modules.datetext.generated.NveDateTextTables;
import java.util.ArrayList;
import java.util.List;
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
public final class NveDateTextAndroidComponentTest {
    private static int packRgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    private static final class RecordingCanvas extends Canvas {
        final List<String> drawn = new ArrayList<>();

        RecordingCanvas(Bitmap bmp) {
            super(bmp);
        }

        @Override
        public void drawText(CharSequence text, int start, int end, float x, float y, Paint paint) {
            drawn.add(text.subSequence(start, end).toString());
            super.drawText(text, start, end, x, y, paint);
        }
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
    public void paintsAllSixModesWithDeterministicClockAndTypography() {
        final Context context = RuntimeEnvironment.getApplication();
        // Fixed UTC clock: 2026-06-15 12:30:00Z = 1781526600L
        final long nowS = 1_781_526_600L;
        final AtomicLong clock = new AtomicLong(nowS);
        final NveAndroidComponentRegistry registry = new NveAndroidComponentRegistry()
                .register(new NveDateTextAndroidComponent(clock::get));
        final NveSceneRenderer renderer = new NveSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        final TestScene s = new TestScene(16, 1L, 1)
                .node(2, 1, 0f, 0f, 160f, 32f) // TIMER
                .node(3, 1, 0f, 36f, 160f, 32f) // BOUNDED_COUNTDOWN
                .node(4, 1, 0f, 72f, 160f, 32f) // RELATIVE
                .node(5, 1, 0f, 108f, 160f, 32f) // TIME
                .node(6, 1, 0f, 144f, 160f, 32f) // DATE
                .node(7, 1, 0f, 180f, 160f, 32f); // OFFSET
        s.table(NveTables.Typography.KEY, NveTables.Typography.WORDS, false)
                .set(1, NveTables.Typography.COLOR, packRgba(240, 240, 245, 255))
                .set(1, NveTables.Typography.FONT_SIZE, 16f);
        final PackedTable dt = s.table(NveDateTextTables.DateText.KEY, NveDateTextTables.DateText.WORDS, false);
        dt.set(2, NveDateTextTables.DateText.TARGET_EPOCH_S, nowS + 125L)
                .set(2, NveDateTextTables.DateText.MODE, NveDateTextTables.Values.DateTextMode.TIMER);
        dt.set(3, NveDateTextTables.DateText.START_EPOCH_S, nowS - 10L)
                .set(3, NveDateTextTables.DateText.TARGET_EPOCH_S, nowS + 90L)
                .set(3, NveDateTextTables.DateText.MODE, NveDateTextTables.Values.DateTextMode.BOUNDED_COUNTDOWN);
        dt.set(4, NveDateTextTables.DateText.TARGET_EPOCH_S, nowS + 3660L)
                .set(4, NveDateTextTables.DateText.MODE, NveDateTextTables.Values.DateTextMode.RELATIVE);
        dt.set(5, NveDateTextTables.DateText.TARGET_EPOCH_S, nowS)
                .set(5, NveDateTextTables.DateText.MODE, NveDateTextTables.Values.DateTextMode.TIME);
        dt.set(6, NveDateTextTables.DateText.TARGET_EPOCH_S, nowS)
                .set(6, NveDateTextTables.DateText.MODE, NveDateTextTables.Values.DateTextMode.DATE);
        dt.set(7, NveDateTextTables.DateText.TARGET_EPOCH_S, nowS - 45L)
                .set(7, NveDateTextTables.DateText.MODE, NveDateTextTables.Values.DateTextMode.OFFSET);
        for (int n = 2; n <= 7; n++) s.primary(n, 1);

        renderer.apply(s.reader(), host);

        final String[] expected = {"2:05", "1:30", "1h 1m", "12:30", "2026-06-15", "-45s"};
        for (int i = 0; i < expected.length; i++) {
            final View v = renderer.viewOf(s.id(2 + i));
            assertTrue(v instanceof NveAndroidPaintView);
            v.measure(
                    View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(32, View.MeasureSpec.EXACTLY));
            v.layout(0, 0, 160, 32);
            final Bitmap bmp = Bitmap.createBitmap(160, 32, Bitmap.Config.ARGB_8888);
            final RecordingCanvas rec = new RecordingCanvas(bmp);
            v.draw(rec);
            assertEquals("mode #" + i + " text", List.of(expected[i]), rec.drawn);
            assertTrue("mode #" + i + " painted pixels", countNonZeroPixels(bmp) > 20);
        }

        // Advance clock by 5s: TIMER 2:05 -> 2:00.
        clock.set(nowS + 5L);
        final View timerView = renderer.viewOf(s.id(2));
        final Bitmap bmp2 = Bitmap.createBitmap(160, 32, Bitmap.Config.ARGB_8888);
        final RecordingCanvas rec2 = new RecordingCanvas(bmp2);
        timerView.draw(rec2);
        assertEquals(List.of("2:00"), rec2.drawn);
    }
}
