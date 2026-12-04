package io.github.nativeview.modules.progress;

import static org.junit.Assert.*;

import android.content.Context;
import android.os.Build;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.ProgressBar;
import android.widget.RemoteViews;
import io.github.nativeview.host.Rgba;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {24, 34})
public final class ProgressRemoteViewsTest {

    @Test
    public void inflatesDeterminateIndeterminateAndTimerIntervalProgress() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final int tint = 0 | (122 << 8) | (255 << 16) | (255 << 24);

        // Determinate
        final ProgressModel det = new ProgressModel(35f, 100f, false, false, 0, 0, true, tint);
        final View detView = ProgressRemoteViews.build(ctx, det, 0L).apply(ctx, new FrameLayout(ctx));
        assertTrue(detView instanceof ProgressBar);
        final ProgressBar detBar = (ProgressBar) detView;
        assertFalse(detBar.isIndeterminate());
        assertEquals(ProgressRemoteViews.PROGRESS_MAX, detBar.getMax());
        assertEquals(350, detBar.getProgress());
        if (Build.VERSION.SDK_INT >= 31) {
            assertNotNull(detBar.getProgressTintList());
            assertEquals(Rgba.toArgb(tint), detBar.getProgressTintList().getDefaultColor());
        }

        // Indeterminate
        final ProgressModel ind = new ProgressModel(0f, 1f, true, false, 0, 0, true, tint);
        final View indView = ProgressRemoteViews.build(ctx, ind, 0L).apply(ctx, new FrameLayout(ctx));
        final ProgressBar indBar = (ProgressBar) indView;
        assertTrue(indBar.isIndeterminate());
        if (Build.VERSION.SDK_INT >= 31) {
            assertNotNull(indBar.getIndeterminateTintList());
            assertEquals(Rgba.toArgb(tint), indBar.getIndeterminateTintList().getDefaultColor());
        }

        // Timer interval with countsDown (untinted)
        final ProgressModel timer = new ProgressModel(0f, 1f, false, true, 1000L, 1400L, false, 0);
        final RemoteViews timerRv = ProgressRemoteViews.build(ctx, timer, 1100L);
        final ProgressBar timerBar = (ProgressBar) timerRv.apply(ctx, new FrameLayout(ctx));
        assertFalse(timerBar.isIndeterminate());
        assertEquals(750, timerBar.getProgress());
        assertNull(timerBar.getProgressTintList());
        assertNull(timerBar.getIndeterminateTintList());
    }
}
