package dev.nve.modules.datetext;

import static org.junit.Assert.*;

import android.content.Context;
import android.text.TextUtils;
import android.view.View;
import android.widget.Chronometer;
import android.widget.FrameLayout;
import android.widget.RemoteViews;
import android.widget.TextView;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {24, 34})
public final class DateTextRemoteViewsTest {

    @Test
    public void inflatesLiveCountdownChronometerOnApi24AndApi34() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final long nowWallMs = 1_700_000_000_000L;
        final long nowElapsedMs = 50_000L;
        final DateTextModel model = new DateTextModel(
                1_699_999_900L, 1_700_000_120L, DateTextModel.Mode.BOUNDED_COUNTDOWN, "Done");

        final RemoteViews rv = DateTextRemoteViews.build(ctx, model, nowWallMs, nowElapsedMs);
        final View view = rv.apply(ctx, new FrameLayout(ctx));
        assertTrue(view instanceof Chronometer);
        final Chronometer chrono = (Chronometer) view;
        assertEquals(170_000L, chrono.getBase());
        assertTrue(chrono.isCountDown());
        assertEquals(TextUtils.TruncateAt.END, chrono.getEllipsize());
    }

    @Test
    public void inflatesStaticFallbackTextViewWithBakedEllipsize() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final DateTextModel date = new DateTextModel(0L, 1_709_215_509L, DateTextModel.Mode.DATE, "--");
        final RemoteViews rv = DateTextRemoteViews.build(ctx, date, 1_700_000_000_000L, 10_000L);
        final View view = rv.apply(ctx, new FrameLayout(ctx));
        assertTrue(view instanceof TextView);
        assertFalse(view instanceof Chronometer);
        final TextView tv = (TextView) view;
        assertEquals("2024-02-29", tv.getText().toString());
        assertEquals(TextUtils.TruncateAt.END, tv.getEllipsize());
    }
}
