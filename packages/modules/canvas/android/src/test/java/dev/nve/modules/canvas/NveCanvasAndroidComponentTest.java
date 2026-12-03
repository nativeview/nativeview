package dev.nve.modules.canvas;

import static org.junit.Assert.assertEquals;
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
import dev.nve.android.TestScene;
import dev.nve.host.FrameHost;
import dev.nve.host.ImageSource;
import dev.nve.host.Key64;
import dev.nve.host.PackedTable;
import dev.nve.modules.canvas.generated.NveCanvasTables;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.HashMap;
import java.util.Map;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

/**
 * End-to-end Android Views pixel test for {@link NveCanvasAndroidComponent} hosted in
 * {@link NveAndroidPaintView} via {@link NveSceneRenderer}.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public class NveCanvasAndroidComponentTest {
    private static final class Resources implements FrameHost {
        final Map<Integer, ByteBuffer> bytes = new HashMap<>();
        final Map<Integer, Key64> kinds = new HashMap<>();
        private Key64 kind = Key64.ZERO;

        @Override public int send(FrameHost.EventWriter writer) { return 0; }
        @Override public boolean dispatchesSynchronously() { return false; }
        @Override public int scrollBy(int nodeId, float dx, float dy) { return 0; }
        @Override public long pressHit(float x, float y) { return 0L; }

        @Override
        public ByteBuffer resource(int id) {
            kind = kinds.getOrDefault(id, Key64.ZERO);
            final ByteBuffer b = bytes.get(id);
            return b == null ? null : b.duplicate();
        }

        @Override
        public Key64 resourceKind() {
            return kind;
        }
    }

    private static ByteBuffer fillRectDrawList(int rgba) {
        final ByteBuffer b = ByteBuffer.allocate(28).order(ByteOrder.LITTLE_ENDIAN)
                .putInt(1)
                .putInt(DrawList.OP_FILL_RECT)
                .putFloat(0f).putFloat(0f).putFloat(16f).putFloat(16f)
                .putInt(rgba);
        b.flip();
        return b;
    }

    private static TestScene canvasScene(long frameId) {
        final TestScene s = new TestScene(16, frameId, 2);
        s.node(2, 1, 0f, 0f, 16f, 16f);
        final PackedTable t = s.table(NveCanvasTables.Canvas.KEY, NveCanvasTables.Canvas.WORDS, false);
        s.set(t, 2, NveCanvasTables.Canvas.DRAW_LIST, 12).primary(2, 0);
        return s;
    }

    private static int sample(View v) {
        v.measure(
                View.MeasureSpec.makeMeasureSpec(16, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(16, View.MeasureSpec.EXACTLY));
        v.layout(0, 0, 16, 16);
        final Bitmap bmp = Bitmap.createBitmap(16, 16, Bitmap.Config.ARGB_8888);
        v.draw(new Canvas(bmp));
        return bmp.getPixel(8, 8);
    }

    @Test
    public void rendererDispatchesCanvasDrawsDirtyResourcesAndCapsClips() {
        final Context context = RuntimeEnvironment.getApplication();
        final FrameLayout root = new FrameLayout(context);
        final NveCanvasAndroidComponent comp = new NveCanvasAndroidComponent();
        final NveSceneRenderer renderer = new NveSceneRenderer(
                context, root, 1f, new NveAndroidComponentRegistry().register(comp));
        final Resources host = new Resources();

        host.bytes.put(12, fillRectDrawList(0xFF0000FF)); // red in RGBA wire order
        host.kinds.put(12, DrawList.KIND);
        final TestScene f1 = canvasScene(1L);
        renderer.apply(f1.reader(), host);
        final View view = renderer.viewOf(f1.id(2));
        assertTrue("nve.canvas realizes NveAndroidPaintView", view instanceof NveAndroidPaintView);
        assertEquals("canvas paints FlatResource FillRect", Color.RED, sample(view));

        host.bytes.put(12, fillRectDrawList(0xFFFF0000)); // blue in RGBA wire order
        final TestScene f2 = canvasScene(2L);
        f2.setDirty(new int[0]);
        f2.getDirtyResources().add(12);
        renderer.apply(f2.reader(), host);
        assertEquals("dirty draw-list resource rebinds canvas", Color.BLUE, sample(view));

        host.kinds.put(12, ImageSource.KIND);
        final TestScene f3 = canvasScene(3L);
        f3.setDirty(new int[0]);
        f3.getDirtyResources().add(12);
        renderer.apply(f3.reader(), host);
        assertEquals("foreign resource kind clears canvas", 0, sample(view));

        // 66 nested clips capped at MAX_CLIP_DEPTH (64) with overflow tracking.
        final int deepOps = DrawList.MAX_CLIP_DEPTH + 2 + 2 + 1 + 1 + 1;
        final ByteBuffer deepBuf = ByteBuffer.allocate(
                DrawList.HEADER_SIZE + (DrawList.MAX_CLIP_DEPTH + 2) * 20 + 3 * 4 + 2 * 24)
                .order(ByteOrder.LITTLE_ENDIAN)
                .putInt(deepOps);
        for (int k = 0; k < DrawList.MAX_CLIP_DEPTH - 1; k++) {
            deepBuf.putInt(DrawList.OP_CLIP_RECT).putFloat(0f).putFloat(0f).putFloat(16f).putFloat(16f);
        }
        deepBuf.putInt(DrawList.OP_CLIP_RECT).putFloat(0f).putFloat(0f).putFloat(6f).putFloat(6f)
                .putInt(DrawList.OP_CLIP_RECT).putFloat(0f).putFloat(0f).putFloat(2f).putFloat(2f)
                .putInt(DrawList.OP_CLIP_RECT).putFloat(0f).putFloat(0f).putFloat(1f).putFloat(1f)
                .putInt(DrawList.OP_RESTORE_CLIP)
                .putInt(DrawList.OP_RESTORE_CLIP)
                .putInt(DrawList.OP_FILL_RECT).putFloat(0f).putFloat(0f).putFloat(16f).putFloat(16f).putInt(0xFF0000FF)
                .putInt(DrawList.OP_RESTORE_CLIP)
                .putInt(DrawList.OP_FILL_RECT).putFloat(10f).putFloat(10f).putFloat(4f).putFloat(4f).putInt(0xFFFF0000);
        deepBuf.flip();

        final Bitmap bmp = Bitmap.createBitmap(16, 16, Bitmap.Config.ARGB_8888);
        final Canvas c = new Canvas(bmp);
        final int beforeSaves = c.getSaveCount();
        assertEquals(null, comp.draw(c, 16, 16, 1f, deepBuf));
        assertEquals("canvas saveCount balanced after 66 nested clips", beforeSaves, c.getSaveCount());
        assertEquals("inside clip #64", Color.RED, bmp.getPixel(3, 3));
        assertEquals("clip #64 stays active after 2 overflow restores", 0, bmp.getPixel(8, 8));
        assertEquals("3rd restore pops clip #64", Color.BLUE, bmp.getPixel(12, 12));
    }
}
