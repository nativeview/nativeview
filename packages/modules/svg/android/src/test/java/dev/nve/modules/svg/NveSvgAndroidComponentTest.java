package dev.nve.modules.svg;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.view.View;
import android.widget.FrameLayout;
import dev.nve.android.NveAndroidComponentRegistry;
import dev.nve.android.NveAndroidPaintView;
import dev.nve.android.NveSceneRenderer;
import dev.nve.android.SvgFixture;
import dev.nve.android.TestScene;
import dev.nve.host.FrameHost;
import dev.nve.host.Key64;
import dev.nve.host.PackedTable;
import dev.nve.modules.svg.generated.NveSvgTables;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

/**
 * End-to-end Android Views pixel parity test for {@link NveSvgAndroidComponent} hosted in
 * {@link NveAndroidPaintView} via {@link NveSceneRenderer}.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public class NveSvgAndroidComponentTest {
    private static final Key64 FOREIGN_KIND = Key64.of("nve.res.foreign");

    private static final class Resources implements FrameHost {
        final Map<Integer, ByteBuffer> bytes = new HashMap<>();
        final Map<Integer, Key64> kinds = new HashMap<>();
        final List<Integer> calls = new ArrayList<>();
        private Key64 kind = Key64.ZERO;

        @Override public int send(FrameHost.EventWriter writer) { return 0; }
        @Override public boolean dispatchesSynchronously() { return false; }
        @Override public int scrollBy(int nodeId, float dx, float dy) { return 0; }
        @Override public long pressHit(float x, float y) { return 0L; }

        @Override
        public ByteBuffer resource(int id) {
            calls.add(id);
            kind = kinds.getOrDefault(id, Key64.ZERO);
            final ByteBuffer b = bytes.get(id);
            return b == null ? null : b.duplicate();
        }

        @Override
        public Key64 resourceKind() {
            return kind;
        }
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

    @Test
    public void paintsSharedFixtureThroughAndroidGraphicsPaths() {
        final NveSvgAndroidComponent comp = new NveSvgAndroidComponent();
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
        final NveAndroidComponentRegistry registry = new NveAndroidComponentRegistry()
                .register(new NveSvgAndroidComponent());
        final NveSceneRenderer renderer = new NveSceneRenderer(context, root, 1f, registry);
        final Resources host = new Resources();
        final byte[] pic = SvgFixture.INSTANCE.getPicture();
        host.bytes.put(12, ByteBuffer.wrap(pic));
        host.kinds.put(12, SvgPicture.KIND);

        final TestScene first = buildSvgScene(1L, null);
        renderer.apply(first.reader(), host);
        final View view = renderer.viewOf(first.id(2));
        assertTrue("nve.svg realizes NveAndroidPaintView", view instanceof NveAndroidPaintView);
        final Bitmap r1 = drawBitmap(view, 100, 100);
        SvgFixture.INSTANCE.check("renderer", 0, false, (x, y) -> r1.getPixel(x, y));

        final TestScene second = buildSvgScene(2L, SvgFixture.INSTANCE.getTint());
        second.setDirty(new int[] {2});
        second.table(NveSvgTables.Svg.KEY, NveSvgTables.Svg.WORDS, false).dirtyOwners(second.id(2));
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

        host.bytes.put(12, ByteBuffer.wrap(pic));
        host.kinds.put(12, FOREIGN_KIND);
        final TestScene fourth = buildSvgScene(4L, null);
        fourth.setDirty(new int[0]);
        fourth.getDirtyResources().add(12);
        renderer.apply(fourth.reader(), host);
        assertEquals("foreign resource kind clears svg", 0, drawBitmap(view, 100, 100).getPixel(15, 15));
    }

    private static TestScene buildSvgScene(long frameId, Integer tint) {
        final TestScene s = new TestScene(16, frameId, 1);
        s.node(2, 1, 0f, 0f, 100f, 100f);
        final PackedTable t = s.table(NveSvgTables.Svg.KEY, NveSvgTables.Svg.WORDS, false);
        s.set(t, 2, NveSvgTables.Svg.PICTURE, 12).primary(2, 0);
        if (tint != null) s.set(t, 2, NveSvgTables.Svg.TINT, tint);
        return s;
    }
}
