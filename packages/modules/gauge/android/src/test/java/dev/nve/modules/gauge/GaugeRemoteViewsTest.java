package dev.nve.modules.gauge;

import static org.junit.Assert.*;

import android.content.Context;
import android.graphics.Bitmap;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.ProgressBar;
import android.widget.RemoteViews;
import android.widget.TextView;
import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {24, 34})
public final class GaugeRemoteViewsTest {

    @After
    public void tearDown() {
        GaugeRemoteViews.clearCache();
    }

    @Test
    public void inflatesLinearGaugeWithProgressAndLabels() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final int tint = 52 | (199 << 8) | (89 << 16) | (255 << 24);
        final GaugeModel model = new GaugeModel(
                75f, 0f, 100f, GaugeModel.Style.LINEAR_CAPACITY, "Battery", "75%", true, tint);

        final RemoteViews rv = GaugeRemoteViews.build(ctx, model, 64);
        final View root = rv.apply(ctx, new FrameLayout(ctx));

        final ProgressBar bar = root.findViewById(R.id.nve_w_gauge_bar);
        final TextView label = root.findViewById(R.id.nve_w_gauge_label);
        final TextView value = root.findViewById(R.id.nve_w_gauge_value);
        assertNotNull(bar);
        assertEquals(GaugeRemoteViews.PROGRESS_MAX, bar.getMax());
        assertEquals(750, bar.getProgress());
        assertFalse(bar.isIndeterminate());
        assertEquals("Battery", label.getText().toString());
        assertEquals("75%", value.getText().toString());
        assertEquals(View.VISIBLE, label.getVisibility());
        assertEquals(View.VISIBLE, value.getVisibility());
    }

    @Test
    public void inflatesCircularGaugeAndCachesBoundedRingBitmap() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final GaugeModel model = new GaugeModel(
                50f, 0f, 100f, GaugeModel.Style.CIRCULAR, "CPU", "50%", false, 0);

        final RemoteViews rv = GaugeRemoteViews.build(ctx, model, 96);
        final View root = rv.apply(ctx, new FrameLayout(ctx));

        final ImageView ring = root.findViewById(R.id.nve_w_gauge_ring);
        final TextView value = root.findViewById(R.id.nve_w_gauge_value);
        final TextView label = root.findViewById(R.id.nve_w_gauge_label);
        assertNotNull(ring);
        assertNotNull(ring.getDrawable());
        assertEquals("50%", value.getText().toString());
        assertEquals("CPU", label.getText().toString());

        final Bitmap first = GaugeRemoteViews.renderCircularRing(
                model, 96, GaugeRemoteViews.DEFAULT_PROGRESS_ARGB, GaugeRemoteViews.DEFAULT_TRACK_ARGB);
        final Bitmap second = GaugeRemoteViews.renderCircularRing(
                model, 96, GaugeRemoteViews.DEFAULT_PROGRESS_ARGB, GaugeRemoteViews.DEFAULT_TRACK_ARGB);
        assertNotNull(first);
        assertSame(first, second);

        // Oversized ring is clamped to MAX_RING_DIM_PX.
        final Bitmap clamped = GaugeRemoteViews.renderCircularRing(
                model, 1024, GaugeRemoteViews.DEFAULT_PROGRESS_ARGB, GaugeRemoteViews.DEFAULT_TRACK_ARGB);
        assertNotNull(clamped);
        assertEquals(GaugeRemoteViews.MAX_RING_DIM_PX, clamped.getWidth());
        assertEquals(GaugeRemoteViews.MAX_RING_DIM_PX, clamped.getHeight());
    }
}
