package io.github.nativeview.modules.toggle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.view.View;
import android.widget.FrameLayout;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvAndroidPaintView;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestResourceHost;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.toggle.generated.NvToggleTables;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public final class NvToggleAndroidComponentTest {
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
        final NvAndroidComponentRegistry registry =
                new NvAndroidComponentRegistry().register(new NvToggleAndroidComponent());
        final NvSceneRenderer renderer = new NvSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        // Frame 1: non-visual children only (display:none, hidden input, inline, hoisted overlay) -> STILL paints!
        final TestScene s1 = new TestScene(16, 1L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 10f, 10f)
                .node(4, 2, 0f, 0f, 10f, 10f)
                .node(5, 2, 0f, 0f, 10f, 10f)
                .node(6, 2, 0f, 0f, 10f, 10f)
                .boxKind(3, NvRuntimeAbi.BOX_KIND_NONE)
                .inline(5)
                .overlay(6, 0f, 0f, 10f, 10f, 0, 1, 0);
        s1.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(2, NvToggleTables.Toggle.CHECKED, true);
        s1.primary(2, 0);
        s1.boxKind(4, NvRuntimeAbi.BOX_KIND_NONE);
        renderer.apply(s1.reader(), host);

        final View view = renderer.viewOf(s1.id(2));
        assertTrue("nv.toggle realizes NvAndroidPaintView", view instanceof NvAndroidPaintView);
        assertTrue("toggle paints when only non-visual/inline/hoisted children exist",
                countNonZeroPixels(drawBitmap(view, 60, 32)) > 400);

        // Frame 2: child-only dirty = {3} (NOT parent 2!) makes child 3 visible -> toggle defers!
        final TestScene s2 = new TestScene(16, 2L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 10f, 10f)
                .node(4, 2, 0f, 0f, 10f, 10f);
        s2.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(2, NvToggleTables.Toggle.CHECKED, true);
        s2.primary(2, 0);
        s2.boxKind(4, NvRuntimeAbi.BOX_KIND_NONE);
        s2.setDirty(new int[] {3});
        renderer.apply(s2.reader(), host);
        assertEquals("child-only dirty={3} defers parent toggle", 0, countNonZeroPixels(drawBitmap(view, 60, 32)));

        // Frame 3: table-only Layout.DISPLAY=NONE on child 3 (dirty = empty, ONLY layoutTbl.dirtyOwners) -> resumes painting!
        final TestScene s3 = new TestScene(16, 3L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 10f, 10f)
                .node(4, 2, 0f, 0f, 10f, 10f);
        s3.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(2, NvToggleTables.Toggle.CHECKED, true);
        s3.primary(2, 0);
        s3.boxKind(4, NvRuntimeAbi.BOX_KIND_NONE);
        final PackedTable layout3 = s3.table(NvTables.Layout.KEY, NvTables.Layout.WORDS, false);
        layout3.set(3, NvTables.Layout.DISPLAY, NvTables.Values.Display.NONE).dirtyOwners(s3.id(3));
        s3.setDirty(new int[0]);
        renderer.apply(s3.reader(), host);
        assertTrue("Layout table-only dirty owner re-syncs parent toggle",
                countNonZeroPixels(drawBitmap(view, 60, 32)) > 400);

        // Frame 4: table-only Layout.DISPLAY change on child 4 (NONE -> FLEX, dirty = empty) -> defers again!
        final TestScene s4 = new TestScene(16, 4L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 10f, 10f)
                .node(4, 2, 0f, 0f, 10f, 10f);
        s4.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(2, NvToggleTables.Toggle.CHECKED, true);
        s4.primary(2, 0);
        s4.table(NvTables.Layout.KEY, NvTables.Layout.WORDS, false)
                .set(3, NvTables.Layout.DISPLAY, NvTables.Values.Display.NONE)
                .set(4, NvTables.Layout.DISPLAY, NvTables.Values.Display.FLEX)
                .dirtyOwners(s4.id(4));
        s4.setDirty(new int[0]);
        renderer.apply(s4.reader(), host);
        assertEquals("Layout table-only dirty owner re-syncs parent toggle",
                0, countNonZeroPixels(drawBitmap(view, 60, 32)));
    }
}
