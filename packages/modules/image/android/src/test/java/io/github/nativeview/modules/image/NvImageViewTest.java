package io.github.nativeview.modules.image;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;

import android.content.Context;
import io.github.nativeview.mediafit.generated.NvMediaFitValues;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;

@RunWith(RobolectricTestRunner.class)
public final class NvImageViewTest {
    @Test
    public void standaloneViewAppliesPropsWithoutSceneController() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final NvImageView view = new NvImageView(ctx);
        view.setAlt("Hero banner");
        view.setFit(NvMediaFitValues.ImageFit.CONTAIN);
        view.setTintArgb(0xFF38BDF8);
        view.setUrl("asset://images/hero.png");

        assertEquals("Hero banner", view.getAlt());
        assertEquals("Hero banner", view.getContentDescription());
        assertEquals("asset://images/hero.png", view.getUrl());
        assertEquals(NvMediaFitValues.ImageFit.CONTAIN, view.framing().fit);
        assertNotNull(view.getColorFilter());

        view.setTintRgba(null);
        view.setUrl(null);
        assertEquals(null, view.getUrl());
    }
}
