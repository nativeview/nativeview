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

        final Bitmap checkedBmp = Bitmap.createBitmap(60, 32, Bitmap.Config.ARGB_8888);
        final int green = packRgba(34, 197, 94, 255);
        assertTrue(painter.draw(new Canvas(checkedBmp), 60f, 32f, 1f, true, false, true, green));
        assertEquals(Color.argb(255, 34, 197, 94), checkedBmp.getPixel(12, 16));
        assertEquals(Color.WHITE, checkedBmp.getPixel(44, 16));

        final Bitmap uncheckedBmp = Bitmap.createBitmap(60, 32, Bitmap.Config.ARGB_8888);
        assertTrue(painter.draw(new Canvas(uncheckedBmp), 60f, 32f, 1f, false, false, true, green));
        assertEquals(Color.WHITE, uncheckedBmp.getPixel(16, 16));
        assertEquals(96, Color.alpha(uncheckedBmp.getPixel(46, 16)));

        final Bitmap disabledBmp = Bitmap.createBitmap(60, 32, Bitmap.Config.ARGB_8888);
        assertTrue(painter.draw(new Canvas(disabledBmp), 60f, 32f, 1f, true, true, true, green));
        assertEquals(127, Color.alpha(disabledBmp.getPixel(12, 16)));
        assertNotEquals(Color.WHITE, disabledBmp.getPixel(44, 16));
    }

    @Test
    public void handlesChildOnlyDeltaTableOnlyMutationsInlineAndHoistedChildren() {
        final Context context = RuntimeEnvironment.getApplication();
        final NveAndroidComponentRegistry registry =
                new NveAndroidComponentRegistry().register(new NveToggleAndroidComponent());
        final NveSceneRenderer renderer = new NveSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        // Frame 1: non-visual children only (display:none, hidden input, inline, hoisted overlay) -> STILL paints!
        final TestScene s1 = new TestScene(16, 1L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 10f, 10f)
                .node(4, 2, 0f, 0f, 10f, 10f)
                .node(5, 2, 0f, 0f, 10f, 10f)
                .node(6, 2, 0f, 0f, 10f, 10f)
                .boxKind(3, NveRuntimeAbi.BOX_KIND_NONE)
                .inline(5)
                .overlay(6, 0f, 0f, 10f, 10f, 0, 1, 0);
        s1.table(NveToggleTables.Toggle.KEY, NveToggleTables.Toggle.WORDS, false)
                .set(2, NveToggleTables.Toggle.CHECKED, true);
        s1.primary(2, 0);
        s1.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS, false)
                .set(4, NveTables.TextInput.INPUT_KIND, NveTables.Values.InputKind.HIDDEN);
        renderer.apply(s1.reader(), host);

        final View view = renderer.viewOf(s1.id(2));
        assertTrue("nve.toggle realizes NveAndroidPaintView", view instanceof NveAndroidPaintView);
        assertTrue("toggle paints when only non-visual/inline/hoisted children exist",
                countNonZeroPixels(drawBitmap(view, 60, 32)) > 400);

        // Frame 2: child-only dirty = {3} (NOT parent 2!) makes child 3 visible -> toggle defers!
        final TestScene s2 = new TestScene(16, 2L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 10f, 10f)
                .node(4, 2, 0f, 0f, 10f, 10f);
        s2.table(NveToggleTables.Toggle.KEY, NveToggleTables.Toggle.WORDS, false)
                .set(2, NveToggleTables.Toggle.CHECKED, true);
        s2.primary(2, 0);
        s2.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS, false)
                .set(4, NveTables.TextInput.INPUT_KIND, NveTables.Values.InputKind.HIDDEN);
        s2.setDirty(new int[] {3});
        renderer.apply(s2.reader(), host);
        assertEquals("child-only dirty={3} defers parent toggle", 0, countNonZeroPixels(drawBitmap(view, 60, 32)));

        // Frame 3: table-only Layout.DISPLAY=NONE on child 3 (dirty = empty, ONLY layoutTbl.dirtyOwners) -> resumes painting!
        final TestScene s3 = new TestScene(16, 3L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 10f, 10f)
                .node(4, 2, 0f, 0f, 10f, 10f);
        s3.table(NveToggleTables.Toggle.KEY, NveToggleTables.Toggle.WORDS, false)
                .set(2, NveToggleTables.Toggle.CHECKED, true);
        s3.primary(2, 0);
        s3.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS, false)
                .set(4, NveTables.TextInput.INPUT_KIND, NveTables.Values.InputKind.HIDDEN);
        final PackedTable layout3 = s3.table(NveTables.Layout.KEY, NveTables.Layout.WORDS, false);
        layout3.set(3, NveTables.Layout.DISPLAY, NveTables.Values.Display.NONE).dirtyOwners(s3.id(3));
        s3.setDirty(new int[0]);
        renderer.apply(s3.reader(), host);
        assertTrue("Layout table-only dirty owner re-syncs parent toggle",
                countNonZeroPixels(drawBitmap(view, 60, 32)) > 400);

        // Frame 4: table-only TextInput.INPUT_KIND change on child 4 (HIDDEN -> TEXT, dirty = empty) -> defers again!
        final TestScene s4 = new TestScene(16, 4L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 10f, 10f)
                .node(4, 2, 0f, 0f, 10f, 10f);
        s4.table(NveToggleTables.Toggle.KEY, NveToggleTables.Toggle.WORDS, false)
                .set(2, NveToggleTables.Toggle.CHECKED, true);
        s4.primary(2, 0);
        s4.table(NveTables.Layout.KEY, NveTables.Layout.WORDS, false)
                .set(3, NveTables.Layout.DISPLAY, NveTables.Values.Display.NONE);
        s4.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS, false)
                .set(4, NveTables.TextInput.INPUT_KIND, NveTables.Values.InputKind.TEXT)
                .dirtyOwners(s4.id(4));
        s4.setDirty(new int[0]);
        renderer.apply(s4.reader(), host);
        assertEquals("TextInput table-only dirty owner re-syncs parent toggle",
                0, countNonZeroPixels(drawBitmap(view, 60, 32)));
    }
}
