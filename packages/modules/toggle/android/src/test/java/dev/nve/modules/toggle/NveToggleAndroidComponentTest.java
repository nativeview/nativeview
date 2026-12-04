package dev.nve.modules.toggle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.view.View;
import android.widget.FrameLayout;
import dev.nve.android.NveAndroidComponentRegistry;
import dev.nve.android.NveAndroidPaintView;
import dev.nve.android.NveSceneRenderer;
import dev.nve.android.TestResourceHost;
import dev.nve.android.TestScene;
import dev.nve.host.PackedTable;
import dev.nve.host.generated.NveRuntimeAbi;
import dev.nve.host.generated.NveTables;
import dev.nve.modules.toggle.generated.NveToggleTables;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public final class NveToggleAndroidComponentTest {
    private static int packRgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    private static Bitmap drawBitmap(View v, int w, int h) {
        v.measure(
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
        v.layout(0, 0, w, h);
        final Bitmap bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        v.draw(new Canvas(bmp));
        return bmp;
    }

    private static int countNonZeroPixels(Bitmap bmp) {
        int count = 0;
        for (int y = 0; y < bmp.getHeight(); y++) {
            for (int x = 0; x < bmp.getWidth(); x++) {
                if ((bmp.getPixel(x, y) >>> 24) != 0) count++;
            }
        }
        return count;
    }

    @Test
    public void paintsCheckedUncheckedTintAndDisabledAlpha() {
        final ToggleCanvasPainter painter = new ToggleCanvasPainter();

        // Checked with custom green tint: track on left, white thumb on right.
        final Bitmap checkedBmp = Bitmap.createBitmap(60, 32, Bitmap.Config.ARGB_8888);
        final int green = packRgba(34, 197, 94, 255);
        assertTrue(painter.draw(new Canvas(checkedBmp), 60f, 32f, 1f, true, false, true, green));
        final int trackPx = checkedBmp.getPixel(12, 16);
        final int thumbPx = checkedBmp.getPixel(44, 16);
        assertEquals(Color.argb(255, 34, 197, 94), trackPx);
        assertEquals(Color.WHITE, thumbPx);

        // Unchecked: thumb on left, muted grey track on right.
        final Bitmap uncheckedBmp = Bitmap.createBitmap(60, 32, Bitmap.Config.ARGB_8888);
        assertTrue(painter.draw(new Canvas(uncheckedBmp), 60f, 32f, 1f, false, false, true, green));
        assertEquals(Color.WHITE, uncheckedBmp.getPixel(16, 16));
        final int uncheckedTrack = uncheckedBmp.getPixel(46, 16);
        assertEquals(96, Color.alpha(uncheckedTrack));

        // Disabled checked: track alpha halved, thumb alpha reduced to 180.
        final Bitmap disabledBmp = Bitmap.createBitmap(60, 32, Bitmap.Config.ARGB_8888);
        assertTrue(painter.draw(new Canvas(disabledBmp), 60f, 32f, 1f, true, true, true, green));
        final int disabledTrack = disabledBmp.getPixel(12, 16);
        assertEquals(127, Color.alpha(disabledTrack));
        assertNotEquals(Color.WHITE, disabledBmp.getPixel(44, 16));
    }

    @Test
    public void rendererDispatchesToggleAndRespectsVisualChildDeferral() {
        final Context context = RuntimeEnvironment.getApplication();
        final NveAndroidComponentRegistry registry =
                new NveAndroidComponentRegistry().register(new NveToggleAndroidComponent());
        final NveSceneRenderer renderer = new NveSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        // Frame 1: standalone toggle with a display:none child and a hidden input child -> STILL paints.
        final TestScene s1 = new TestScene(16, 1L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 10f, 10f)
                .node(4, 2, 0f, 0f, 10f, 10f)
                .boxKind(3, NveRuntimeAbi.BOX_KIND_NONE);
        final PackedTable toggleTbl1 = s1.table(NveToggleTables.Toggle.KEY, NveToggleTables.Toggle.WORDS, false);
        toggleTbl1.set(2, NveToggleTables.Toggle.CHECKED, true);
        s1.primary(2, 0);
        final PackedTable inputTbl1 = s1.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS, false);
        inputTbl1.set(4, NveTables.TextInput.INPUT_KIND, NveTables.Values.InputKind.HIDDEN);
        renderer.apply(s1.reader(), host);

        final View view = renderer.viewOf(s1.id(2));
        assertTrue("nve.toggle realizes NveAndroidPaintView", view instanceof NveAndroidPaintView);
        final Bitmap b1 = drawBitmap(view, 60, 32);
        assertTrue("toggle paints when only non-visual children exist", countNonZeroPixels(b1) > 400);

        // Frame 2: child 3 becomes visible -> toggle defers painting to visual child.
        final TestScene s2 = new TestScene(16, 2L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 10f, 10f)
                .node(4, 2, 0f, 0f, 10f, 10f);
        final PackedTable toggleTbl2 = s2.table(NveToggleTables.Toggle.KEY, NveToggleTables.Toggle.WORDS, false);
        toggleTbl2.set(2, NveToggleTables.Toggle.CHECKED, true);
        s2.primary(2, 0);
        final PackedTable inputTbl2 = s2.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS, false);
        inputTbl2.set(4, NveTables.TextInput.INPUT_KIND, NveTables.Values.InputKind.HIDDEN);
        s2.setDirty(new int[] {2, 3});
        renderer.apply(s2.reader(), host);

        final Bitmap b2 = drawBitmap(view, 60, 32);
        assertEquals("toggle defers painting when visual child exists", 0, countNonZeroPixels(b2));
    }
}
