package io.github.nativeview.modules.datetext;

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

        // hasTextColor = true applies to static TextView.
        final int textColor = 0xFF224466;
        final View colored = DateTextRemoteViews.build(ctx, date, 1_700_000_000_000L, 10_000L, true, textColor)
                .apply(ctx, new FrameLayout(ctx));
        assertEquals(textColor, ((TextView) colored).getCurrentTextColor());
    }

    @Test
    public void inflatesTimerModesTextColorAndElapsedOverflowFallback() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final long nowWallMs = 1_700_000_000_000L;
        final long nowElapsedMs = 80_000L;
        final int textColor = 0xFF336699;

        // TIMER stopwatch from startEpochS -> countDown == false, custom text color applied.
        final DateTextModel stopwatch = new DateTextModel(
                1_699_999_955L, 0L, DateTextModel.Mode.TIMER, "--");
        final View swView = DateTextRemoteViews.build(ctx, stopwatch, nowWallMs, nowElapsedMs, true, textColor)
                .apply(ctx, new FrameLayout(ctx));
        assertTrue(swView instanceof Chronometer);
        final Chronometer swChrono = (Chronometer) swView;
        assertFalse(swChrono.isCountDown());
        assertEquals(nowElapsedMs - 45_000L, swChrono.getBase());
        assertEquals(textColor, swChrono.getCurrentTextColor());

        // TIMER toward future target -> countDown == true.
        final DateTextModel futureTimer = new DateTextModel(
                0L, 1_700_000_030L, DateTextModel.Mode.TIMER, "--");
        final View futView = DateTextRemoteViews.build(ctx, futureTimer, nowWallMs, nowElapsedMs)
                .apply(ctx, new FrameLayout(ctx));
        assertTrue(futView instanceof Chronometer);
        final Chronometer futChrono = (Chronometer) futView;
        assertTrue(futChrono.isCountDown());
        assertEquals(nowElapsedMs + 30_000L, futChrono.getBase());

        // TIMER past target -> countDown == false.
        final DateTextModel pastTimer = new DateTextModel(
                0L, 1_699_999_970L, DateTextModel.Mode.TIMER, "--");
        final View pastView = DateTextRemoteViews.build(ctx, pastTimer, nowWallMs, nowElapsedMs)
                .apply(ctx, new FrameLayout(ctx));
        assertTrue(pastView instanceof Chronometer);
        final Chronometer pastChrono = (Chronometer) pastView;
        assertFalse(pastChrono.isCountDown());
        assertEquals(nowElapsedMs - 30_000L, pastChrono.getBase());

        // Overflowing nowElapsedMs near Long.MAX_VALUE degrades to static TextView instead of clamping Chronometer.
        final View overflowView = DateTextRemoteViews.build(ctx, futureTimer, nowWallMs, Long.MAX_VALUE - 5_000L)
                .apply(ctx, new FrameLayout(ctx));
        assertTrue(overflowView instanceof TextView);
        assertFalse(overflowView instanceof Chronometer);
        assertEquals("0:30", ((TextView) overflowView).getText().toString());
    }
}
