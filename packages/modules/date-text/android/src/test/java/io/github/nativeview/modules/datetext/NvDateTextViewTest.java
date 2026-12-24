package io.github.nativeview.modules.datetext;

import static org.junit.Assert.assertEquals;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;

@RunWith(RobolectricTestRunner.class)
public final class NvDateTextViewTest {
    @Test
    public void standaloneViewFormatsAndDrawsWithoutSceneController() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final NvDateTextView view = new NvDateTextView(ctx);
        view.setEpochMs(1_000_000L, 1_095_000L);
        view.setMode(DateTextModel.Mode.BOUNDED_COUNTDOWN);
        view.setFallback("0:00");
        view.setFixedNowEpochSeconds(1_030L);
        view.setColorArgb(0xFF38BDF8);

        assertEquals(1_000L, view.getStartEpochS());
        assertEquals(1_095L, view.getTargetEpochS());
        assertEquals("1:05", view.getFormattedText());
        assertEquals("1:05", view.getContentDescription());

        view.layout(0, 0, 160, 40);
        final Bitmap bmp = Bitmap.createBitmap(160, 40, Bitmap.Config.ARGB_8888);
        view.draw(new Canvas(bmp));

        view.setModel(new DateTextModel(0L, 1_709_215_509L, DateTextModel.Mode.DATE, ""));
        assertEquals("2024-02-29", view.getFormattedText());
    }
}
