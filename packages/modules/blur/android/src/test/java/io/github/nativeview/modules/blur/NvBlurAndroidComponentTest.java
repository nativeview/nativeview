package io.github.nativeview.modules.blur;

import io.github.nativeview.host.Rgba;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNotSame;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.view.View;
import android.widget.FrameLayout;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestResourceHost;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.blur.generated.NvBlurTables;
import io.github.nativeview.modules.blur.generated.NvBlurTables.Values.BlurMaterial;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

@RunWith(RobolectricTestRunner.class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public class NvBlurAndroidComponentTest {
    private static TestScene blurScene(
            long frameId,
            int material,
            float intensity,
            boolean hasTint,
            int tintRgba,
            float borderRadius,
            int cornerCurve) {
        final TestScene s = new TestScene(16, frameId, 1);
        s.node(2, 1, 0f, 0f, 64f, 64f);
        final PackedTable t = s.table(NvBlurTables.BlurSurface.KEY, NvBlurTables.BlurSurface.WORDS, false);
        s.set(t, 2, NvBlurTables.BlurSurface.MATERIAL, material)
                .set(t, 2, NvBlurTables.BlurSurface.INTENSITY, Float.floatToRawIntBits(intensity));
        if (hasTint) {
            s.set(t, 2, NvBlurTables.BlurSurface.TINT, tintRgba);
        }
        s.primary(2, 0);
        final PackedTable v = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, true);
        s.set(v, 2, NvTables.Visual.BORDER_RADIUS, Float.floatToRawIntBits(borderRadius))
                .set(v, 2, NvTables.Visual.CORNER_CURVE, cornerCurve)
                .set(v, 2, NvTables.Visual.OPACITY, Float.floatToRawIntBits(1.0f));
        return s;
    }

    private static Bitmap renderView(View view, int w, int h) {
        view.measure(
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
        view.layout(0, 0, w, h);
        final Bitmap bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        view.draw(new Canvas(bmp));
        return bmp;
    }

    @Test
    @Config(sdk = {34})
    public void api31PlusAppliesRenderEffectClipsCornersHostsChildrenAndDetachesCleanly() {
        final Context context = RuntimeEnvironment.getApplication();
        final FrameLayout root = new FrameLayout(context);
        final NvBlurAndroidComponent comp = new NvBlurAndroidComponent();
        final NvAndroidComponentRegistry registry = new NvAndroidComponentRegistry().register(comp);
        final NvSceneRenderer renderer = new NvSceneRenderer(context, root, 2.0f, registry);
        final TestResourceHost host = new TestResourceHost();

        final int tint = Rgba.pack(30, 90, 200, 140);
        final TestScene f1 = blurScene(
                1L, BlurMaterial.REGULAR, 1.0f, true, tint, 14.0f, NvTables.Values.CornerCurve.CONTINUOUS);
        renderer.apply(f1.reader(), host);

        final View view = renderer.viewOf(f1.id(2));
        assertTrue("nv.blur_surface realizes NvBlurSurfaceView", view instanceof NvBlurSurfaceView);
        final NvBlurSurfaceView blurView = (NvBlurSurfaceView) view;
        assertEquals(1, comp.mountedCount());
        assertNotNull(comp.childContainer(blurView));
        assertNotSame(blurView, comp.childContainer(blurView));
        assertTrue("API 34 attaches RenderEffect", blurView.hasRenderEffect());
        assertEquals(32.0f, blurView.blurRadiusPx(), 1e-3f);

        final Bitmap bmp = renderView(blurView, 64, 64);
        assertTrue("center pixel has non-zero tinted alpha", Color.alpha(bmp.getPixel(32, 32)) > 80);
        assertEquals("continuous corner is clipped cleanly", 0, Color.alpha(bmp.getPixel(0, 0)));

        // Frame 2: Thick @ 0.5 -> 12dp * 2.0 density = 24px.
        final TestScene f2 = blurScene(
                2L, BlurMaterial.THICK, 0.5f, true, tint, 14.0f, NvTables.Values.CornerCurve.CIRCULAR);
        renderer.apply(f2.reader(), host);
        assertTrue(blurView.hasRenderEffect());
        assertEquals(24.0f, blurView.blurRadiusPx(), 1e-3f);

        // Frame 3: intensity = 0 clears RenderEffect while retaining tint fallback.
        final TestScene f3 = blurScene(
                3L, BlurMaterial.REGULAR, 0.0f, true, tint, 10.0f, NvTables.Values.CornerCurve.CIRCULAR);
        renderer.apply(f3.reader(), host);
        assertFalse("zero intensity clears RenderEffect", blurView.hasRenderEffect());
        assertEquals(0.0f, blurView.blurRadiusPx(), 1e-3f);

        // Frame 4: restore blur then clear renderer -> detach releases RenderEffect with zero leaks.
        final TestScene f4 = blurScene(
                4L, BlurMaterial.CHROME, 1.0f, false, 0, 8.0f, NvTables.Values.CornerCurve.CIRCULAR);
        renderer.apply(f4.reader(), host);
        assertTrue(blurView.hasRenderEffect());
        renderer.clear();
        assertEquals(0, comp.mountedCount());
        assertFalse("detach clears RenderEffect", blurView.hasRenderEffect());
        assertNull(blurView.currentProps());
    }

    @Test
    @Config(sdk = {28})
    public void preApi31GracefullyFallsBackToTranslucentTintWithoutRenderEffect() {
        final Context context = RuntimeEnvironment.getApplication();
        final FrameLayout root = new FrameLayout(context);
        final NvBlurAndroidComponent comp = new NvBlurAndroidComponent();
        final NvAndroidComponentRegistry registry = new NvAndroidComponentRegistry().register(comp);
        final NvSceneRenderer renderer = new NvSceneRenderer(context, root, 1.0f, registry);
        final TestResourceHost host = new TestResourceHost();

        final int tint = Rgba.pack(20, 120, 180, 128);
        final TestScene f1 = blurScene(
                1L, BlurMaterial.THICK, 1.0f, true, tint, 12.0f, NvTables.Values.CornerCurve.CIRCULAR);
        renderer.apply(f1.reader(), host);

        final NvBlurSurfaceView blurView = (NvBlurSurfaceView) renderer.viewOf(f1.id(2));
        assertNotNull(blurView);
        assertFalse("API 28 skips API 31 RenderEffect cleanly", blurView.hasRenderEffect());
        assertEquals(24.0f, blurView.blurRadiusPx(), 1e-3f);

        final Bitmap bmp = renderView(blurView, 64, 64);
        assertTrue("API 28 fallback renders frosted + tinted interior", Color.alpha(bmp.getPixel(32, 32)) > 80);
        assertEquals("API 28 fallback clips rounded corner", 0, Color.alpha(bmp.getPixel(0, 0)));

        renderer.clear();
        assertEquals(0, comp.mountedCount());
    }
}
