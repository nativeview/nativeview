package io.github.nativeview.modules.svg;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.view.View;
import android.widget.FrameLayout;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvAndroidPaintView;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestResourceHost;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.svg.generated.NvSvgPicture;
import io.github.nativeview.modules.svg.generated.NvSvgTables;
import java.nio.ByteBuffer;
import java.util.concurrent.atomic.AtomicInteger;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

/**
 * End-to-end Android Views pixel parity test for {@link NvSvgAndroidComponent} hosted in
 * {@link NvAndroidPaintView} via {@link NvSceneRenderer}.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public class NvSvgAndroidComponentTest {
    private static final Key64 FOREIGN_KIND = Key64.of("nv.res.foreign");

    private static Bitmap drawBitmap(View v, int w, int h) {
        v.measure(
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
        v.layout(0, 0, w, h);
        final Bitmap bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        v.draw(new Canvas(bmp));
        return bmp;
    }

    @Test
    public void paintsSharedFixtureThroughAndroidGraphicsPaths() {
        final NvSvgAndroidComponent comp = new NvSvgAndroidComponent();
        final byte[] pic = SvgFixture.INSTANCE.getPicture();
        final Bitmap b100 = Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888);
        comp.drawPicture(new Canvas(b100), 100, 100, pic, false, 0);
        SvgFixture.INSTANCE.check("android 100x100", 0, false, (x, y) -> b100.getPixel(x, y));

        final Bitmap b200 = Bitmap.createBitmap(200, 100, Bitmap.Config.ARGB_8888);
        comp.drawPicture(new Canvas(b200), 200, 100, pic, false, 0);
        SvgFixture.INSTANCE.check("android 200x100", 50, false, (x, y) -> b200.getPixel(x, y));

        final Bitmap bTint = Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888);
        comp.drawPicture(new Canvas(bTint), 100, 100, pic, true, SvgFixture.INSTANCE.getTint());
        SvgFixture.INSTANCE.check("android tint", 0, true, (x, y) -> bTint.getPixel(x, y));

        final byte[] bad = pic.clone();
        bad[28] = 77;
        final Bitmap bBad = Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888);
        comp.drawPicture(new Canvas(bBad), 100, 100, bad, false, 0);
        assertEquals("malformed picture paints nothing", 0, bBad.getPixel(15, 15));
    }

    @Test
    public void rendererDispatchesSvgIntoPaintViewWithTintAndDirtyResources() {
        final Context context = RuntimeEnvironment.getApplication();
        final FrameLayout root = new FrameLayout(context);
        final NvAndroidComponentRegistry registry = new NvAndroidComponentRegistry()
                .register(new NvSvgAndroidComponent());
        final NvSceneRenderer renderer = new NvSceneRenderer(context, root, 1f, registry);
        final TestResourceHost host = new TestResourceHost();
        final byte[] pic = SvgFixture.INSTANCE.getPicture();
        host.put(12, SvgPicture.KIND, ByteBuffer.wrap(pic));

        final TestScene first = buildSvgScene(1L, null);
        renderer.apply(first.reader(), host);
        final View view = renderer.viewOf(first.id(2));
        assertTrue("nv.svg realizes NvAndroidPaintView", view instanceof NvAndroidPaintView);
        final Bitmap r1 = drawBitmap(view, 100, 100);
        SvgFixture.INSTANCE.check("renderer", 0, false, (x, y) -> r1.getPixel(x, y));

        final TestScene second = buildSvgScene(2L, SvgFixture.INSTANCE.getTint());
        second.setDirty(new int[] {2});
        second.table(NvSvgTables.Svg.KEY, NvSvgTables.Svg.WORDS, false).dirtyOwners(second.id(2));
        renderer.apply(second.reader(), host);
        final Bitmap r2 = drawBitmap(view, 100, 100);
        SvgFixture.INSTANCE.check("renderer tint", 0, true, (x, y) -> r2.getPixel(x, y));

        final int calls = host.calls.size();
        final byte[] bad = pic.clone();
        bad[28] = 77;
        host.bytes.put(12, ByteBuffer.wrap(bad));
        final TestScene third = buildSvgScene(3L, null);
        third.setDirty(new int[0]);
        third.getDirtyResources().add(12);
        renderer.apply(third.reader(), host);
        assertEquals("a dirty picture is re-read once", calls + 1, host.calls.size());
        assertEquals("redefined malformed bytes paint nothing", 0, drawBitmap(view, 100, 100).getPixel(15, 15));

        host.put(12, FOREIGN_KIND, ByteBuffer.wrap(pic));
        final TestScene fourth = buildSvgScene(4L, null);
        fourth.setDirty(new int[0]);
        fourth.getDirtyResources().add(12);
        renderer.apply(fourth.reader(), host);
        assertEquals("foreign resource kind clears svg", 0, drawBitmap(view, 100, 100).getPixel(15, 15));
    }

    @Test
    public void untintedInheritsTypographyColorAndTintInvariantSkipsInvalidation() {
        final Context context = RuntimeEnvironment.getApplication();
        final FrameLayout root = new FrameLayout(context);
        final NvSvgAndroidComponent comp = new NvSvgAndroidComponent();
        final NvAndroidComponentRegistry registry = new NvAndroidComponentRegistry().register(comp);
        final NvSceneRenderer renderer = new NvSceneRenderer(context, root, 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        final int[] ccOps = new int[] {
            NvSvgPicture.OP_MOVE_TO, SvgModelTest.f(0f), SvgModelTest.f(0f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(24f), SvgModelTest.f(0f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(24f), SvgModelTest.f(24f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(0f), SvgModelTest.f(24f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH,
            NvSvgPicture.PAINT_FILL | NvSvgPicture.PAINT_FILL_CURRENT_COLOR,
            0xFF << 24,
            0,
            SvgModelTest.f(0f),
        };
        final int[] fixedOps = new int[] {
            NvSvgPicture.OP_MOVE_TO, SvgModelTest.f(0f), SvgModelTest.f(0f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(24f), SvgModelTest.f(0f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(24f), SvgModelTest.f(24f),
            NvSvgPicture.OP_LINE_TO, SvgModelTest.f(0f), SvgModelTest.f(24f),
            NvSvgPicture.OP_CLOSE,
            NvSvgPicture.OP_PAINT_PATH,
            NvSvgPicture.PAINT_FILL,
            SvgModelTest.rgba(255, 0, 0, 255),
            0,
            SvgModelTest.f(0f),
        };
        final byte[] ccPic = SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 6, ccOps);
        final byte[] fixedPic = SvgModelTest.buildPicture(0f, 0f, 24f, 24f, 6, fixedOps);
        host.put(20, SvgPicture.KIND, ByteBuffer.wrap(ccPic));
        host.put(21, SvgPicture.KIND, ByteBuffer.wrap(fixedPic));

        // Untinted currentColor icon inherits parent Typography.color (green).
        final int green = SvgModelTest.rgba(0, 200, 80, 255);
        final TestScene s1 = new TestScene(16, 1L, 1);
        s1.node(2, 1, 0f, 0f, 40f, 40f);
        s1.node(3, 2, 0f, 0f, 40f, 40f);
        final PackedTable typo1 = s1.table(NvTables.Typography.KEY, NvTables.Typography.WORDS, false);
        s1.set(typo1, 2, NvTables.Typography.COLOR, green);
        final PackedTable svg1 = s1.table(NvSvgTables.Svg.KEY, NvSvgTables.Svg.WORDS, false);
        s1.set(svg1, 3, NvSvgTables.Svg.PICTURE, 20).primary(3, 1);
        renderer.apply(s1.reader(), host);
        final View view = renderer.viewOf(s1.id(3));
        assertEquals(0xFF00C850, drawBitmap(view, 40, 40).getPixel(20, 20));

        // Tint-invariant fixed-color picture skips invalidation when tint changes.
        final NvSvgAndroidComponent direct = new NvSvgAndroidComponent();
        final AtomicInteger invalidations = new AtomicInteger();
        final TestScene f1 = new TestScene(16, 1L, 2);
        f1.node(2, 1, 0f, 0f, 40f, 40f);
        final PackedTable ft1 = f1.table(NvSvgTables.Svg.KEY, NvSvgTables.Svg.WORDS, false);
        f1.set(ft1, 2, NvSvgTables.Svg.PICTURE, 21).primary(2, 0);
        direct.prepareBatch(f1.reader(), f1.reader().findTable(NvSvgTables.Svg.KEY), host, 1f, true, id -> invalidations.incrementAndGet());
        assertEquals(1, invalidations.get());

        final TestScene f2 = new TestScene(16, 2L, 2);
        f2.node(2, 1, 0f, 0f, 40f, 40f);
        final PackedTable ft2 = f2.table(NvSvgTables.Svg.KEY, NvSvgTables.Svg.WORDS, false);
        f2.set(ft2, 2, NvSvgTables.Svg.PICTURE, 21).primary(2, 0);
        f2.set(ft2, 2, NvSvgTables.Svg.TINT, green);
        f2.setDirty(new int[] {2});
        ft2.dirtyOwners(f2.id(2));
        direct.prepareBatch(f2.reader(), f2.reader().findTable(NvSvgTables.Svg.KEY), host, 1f, false, id -> invalidations.incrementAndGet());
        assertEquals("tint change on fixed-color picture must not invalidate", 1, invalidations.get());
    }

    private static TestScene buildSvgScene(long frameId, Integer tint) {
        final TestScene s = new TestScene(16, frameId, 1);
        s.node(2, 1, 0f, 0f, 100f, 100f);
        final PackedTable t = s.table(NvSvgTables.Svg.KEY, NvSvgTables.Svg.WORDS, false);
        s.set(t, 2, NvSvgTables.Svg.PICTURE, 12).primary(2, 0);
        if (tint != null) s.set(t, 2, NvSvgTables.Svg.TINT, tint);
        return s;
    }
}
