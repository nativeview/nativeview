package io.github.nativeview.modules.gauge;

import static org.junit.Assert.*;

import android.content.Context;
import android.graphics.Bitmap;
import android.os.Build;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.ProgressBar;
import android.widget.RemoteViews;
import android.widget.TextView;
import io.github.nativeview.host.Rgba;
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

        final ProgressBar bar = root.findViewById(R.id.nv_w_gauge_bar);
        final TextView label = root.findViewById(R.id.nv_w_gauge_label);
        final TextView value = root.findViewById(R.id.nv_w_gauge_value);
        assertNotNull(bar);
        assertEquals(GaugeRemoteViews.PROGRESS_MAX, bar.getMax());
        assertEquals(750, bar.getProgress());
        assertFalse(bar.isIndeterminate());
        assertEquals("Battery", label.getText().toString());
        assertEquals("75%", value.getText().toString());
        assertEquals(View.VISIBLE, label.getVisibility());
        assertEquals(View.VISIBLE, value.getVisibility());
        if (Build.VERSION.SDK_INT >= 31) {
            assertNotNull(bar.getProgressTintList());
            assertEquals(Rgba.toArgb(tint), bar.getProgressTintList().getDefaultColor());
        }

        // Empty label and valueText hide header and text views; untinted has no tint list.
        final GaugeModel minimal = new GaugeModel(
                40f, 0f, 100f, GaugeModel.Style.LINEAR, "", "", false, 0);
        final View minRoot = GaugeRemoteViews.build(ctx, minimal, 64).apply(ctx, new FrameLayout(ctx));
        assertEquals(View.GONE, minRoot.findViewById(R.id.nv_w_gauge_header).getVisibility());
        assertEquals(View.GONE, minRoot.findViewById(R.id.nv_w_gauge_label).getVisibility());
        assertEquals(View.GONE, minRoot.findViewById(R.id.nv_w_gauge_value).getVisibility());
        final ProgressBar minBar = minRoot.findViewById(R.id.nv_w_gauge_bar);
        assertNull(minBar.getProgressTintList());

        // Optional text-color override on linear gauge.
        final int textArgb = 0xFF112233;
        final View coloredRoot = GaugeRemoteViews.build(ctx, model, 64, true, textArgb)
                .apply(ctx, new FrameLayout(ctx));
        assertEquals(textArgb, ((TextView) coloredRoot.findViewById(R.id.nv_w_gauge_label)).getCurrentTextColor());
        assertEquals(textArgb, ((TextView) coloredRoot.findViewById(R.id.nv_w_gauge_value)).getCurrentTextColor());
    }

    @Test
    public void inflatesCircularGaugeAndCachesBoundedRingBitmap() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final GaugeModel model = new GaugeModel(
                50f, 0f, 100f, GaugeModel.Style.CIRCULAR, "CPU", "50%", false, 0);

        final RemoteViews rv = GaugeRemoteViews.build(ctx, model, 96);
        final View root = rv.apply(ctx, new FrameLayout(ctx));

        final ImageView ring = root.findViewById(R.id.nv_w_gauge_ring);
        final TextView value = root.findViewById(R.id.nv_w_gauge_value);
        final TextView label = root.findViewById(R.id.nv_w_gauge_label);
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

        // Small positive sizes (1..4 px) render cleanly without degenerate/inverted ovals.
        for (int sizePx : new int[] {1, 2, 3, 4}) {
            final Bitmap tiny = GaugeRemoteViews.renderCircularRing(
                    model, sizePx, GaugeRemoteViews.DEFAULT_PROGRESS_ARGB, GaugeRemoteViews.DEFAULT_TRACK_ARGB);
            assertNotNull(tiny);
            assertEquals(sizePx, tiny.getWidth());
            assertEquals(sizePx, tiny.getHeight());
        }

        // Non-positive sizes return null and are not masked to 1px in build(...).
        assertNull(GaugeRemoteViews.renderCircularRing(
                model, 0, GaugeRemoteViews.DEFAULT_PROGRESS_ARGB, GaugeRemoteViews.DEFAULT_TRACK_ARGB));
        assertNull(GaugeRemoteViews.renderCircularRing(
                model, -8, GaugeRemoteViews.DEFAULT_PROGRESS_ARGB, GaugeRemoteViews.DEFAULT_TRACK_ARGB));

        final View zeroRingRoot = GaugeRemoteViews.build(ctx, model, 0).apply(ctx, new FrameLayout(ctx));
        final ImageView zeroRing = zeroRingRoot.findViewById(R.id.nv_w_gauge_ring);
        assertNull(zeroRing.getDrawable());
        assertEquals(View.GONE, zeroRing.getVisibility());

        // Empty label and valueText hide circular TextViews; optional text-color override applies.
        final GaugeModel emptyTextCircular = new GaugeModel(
                50f, 0f, 100f, GaugeModel.Style.CIRCULAR_CAPACITY, "", "", false, 0);
        final View emptyCircularRoot = GaugeRemoteViews.build(ctx, emptyTextCircular, 64)
                .apply(ctx, new FrameLayout(ctx));
        assertEquals(View.GONE, emptyCircularRoot.findViewById(R.id.nv_w_gauge_label).getVisibility());
        assertEquals(View.GONE, emptyCircularRoot.findViewById(R.id.nv_w_gauge_value).getVisibility());

        final int textArgb = 0xFF445566;
        final View coloredCircular = GaugeRemoteViews.build(
                        ctx, model, 64, GaugeRemoteViews.DEFAULT_PROGRESS_ARGB, GaugeRemoteViews.DEFAULT_TRACK_ARGB,
                        true, textArgb)
                .apply(ctx, new FrameLayout(ctx));
        assertEquals(textArgb, ((TextView) coloredCircular.findViewById(R.id.nv_w_gauge_label)).getCurrentTextColor());
        assertEquals(textArgb, ((TextView) coloredCircular.findViewById(R.id.nv_w_gauge_value)).getCurrentTextColor());
    }
}
