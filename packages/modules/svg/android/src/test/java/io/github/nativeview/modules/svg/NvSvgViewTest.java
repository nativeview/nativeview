package io.github.nativeview.modules.svg;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.view.View;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public final class NvSvgViewTest {
    @Test
    public void setsPropertiesAndDrawsPicture() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final NvSvgView view = new NvSvgView(ctx);
        assertNull(view.getPictureBytes());
        assertFalse(view.setPictureBytes(new byte[] {1, 2, 3}));

        final byte[] picture = SvgFixture.INSTANCE.getPicture();
        assertTrue(view.setPictureBytes(picture));
        assertNotNull(view.getPictureBytes());

        view.setTint(0xFF22C55E);
        assertEquals(Integer.valueOf(0xFF22C55E), view.getTint());
        view.setMirrorDirectional(true);
        assertTrue(view.isMirrorDirectional());
        view.setOpacity(0.75f);
        assertEquals(0.75f, view.getOpacity(), 1e-6f);

        view.measure(
                View.MeasureSpec.makeMeasureSpec(64, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(64, View.MeasureSpec.EXACTLY));
        view.layout(0, 0, 64, 64);

        final Bitmap bmp = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888);
        final Canvas canvas = new Canvas(bmp);
        view.draw(canvas);
        bmp.recycle();
    }
}
