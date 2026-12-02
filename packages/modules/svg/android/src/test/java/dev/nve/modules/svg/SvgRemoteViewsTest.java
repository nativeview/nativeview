package dev.nve.modules.svg;

import static org.junit.Assert.*;

import android.content.Context;
import android.graphics.Bitmap;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.RemoteViews;
import dev.nve.host.SvgPicture;
import dev.nve.host.generated.NveSvgPicture;
import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {24, 34})
public final class SvgRemoteViewsTest {

    @After
    public void tearDown() {
        SvgRemoteViews.clearCache();
    }

    private static SvgModel sampleModel(boolean hasTint, int tintRgba, boolean mirrorDirectional) {
        final int[] ops = new int[] {
            NveSvgPicture.OP_MOVE_TO, SvgModelTest.f(2f), SvgModelTest.f(2f),
            NveSvgPicture.OP_LINE_TO, SvgModelTest.f(22f), SvgModelTest.f(2f),
            NveSvgPicture.OP_LINE_TO, SvgModelTest.f(22f), SvgModelTest.f(22f),
            NveSvgPicture.OP_CLOSE,
            NveSvgPicture.OP_PAINT_PATH,
            SvgPicture.PAINT_FILL | SvgPicture.PAINT_FILL_CURRENT_COLOR,
            0xFF << 24,
            0,
            SvgModelTest.f(0f),
        };
        final byte[] raw = SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 5, ops);
        return SvgModel.decode(raw, hasTint, tintRgba, mirrorDirectional);
    }

    @Test
    public void inflatesRemoteViewsAndCachesBoundedBitmaps() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final SvgModel model = sampleModel(true, SvgModelTest.rgba(0, 122, 255, 255), true);
        assertNotNull(model);

        final RemoteViews rv = SvgRemoteViews.build(ctx, model, 48, 48, false, "Arrow");
        final FrameLayout parent = new FrameLayout(ctx);
        final View inflated = rv.apply(ctx, parent);
        assertTrue(inflated instanceof ImageView);
        assertEquals("Arrow", inflated.getContentDescription());

        // LRU cache returns the exact same Bitmap for identical key.
        final Bitmap first = SvgRemoteViews.renderBitmap(model, 48, 48, false);
        final Bitmap second = SvgRemoteViews.renderBitmap(model, 48, 48, false);
        assertNotNull(first);
        assertSame(first, second);
        assertEquals(48, first.getWidth());
        assertEquals(48, first.getHeight());
        assertTrue(SvgRemoteViews.cacheSizeBytes() > 0);

        // RTL mirroring and different tint produce distinct cached entries.
        final Bitmap rtl = SvgRemoteViews.renderBitmap(model, 48, 48, true);
        assertNotNull(rtl);
        assertNotSame(first, rtl);

        final SvgModel untinted = sampleModel(false, 0, true);
        final Bitmap untintedBmp = SvgRemoteViews.renderBitmap(untinted, 48, 48, false);
        assertNotNull(untintedBmp);
        assertNotSame(first, untintedBmp);
    }

    @Test
    public void clampsOversizedDimensionsToProtectBinderCap() {
        final SvgModel model = sampleModel(false, 0, false);
        final Bitmap clamped = SvgRemoteViews.renderBitmap(model, 1024, 512, false);
        assertNotNull(clamped);
        assertEquals(SvgRemoteViews.MAX_BITMAP_DIM_PX, clamped.getWidth());
        assertEquals(SvgRemoteViews.MAX_BITMAP_DIM_PX / 2, clamped.getHeight());

        assertNull(SvgRemoteViews.clampDimensions(0, 48, 256));
        assertNull(SvgRemoteViews.clampDimensions(48, -1, 256));
        assertNull(SvgRemoteViews.renderBitmap(model, 0, 48, false));
    }
}
