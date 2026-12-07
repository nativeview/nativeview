package io.github.nativeview.modules.canvas;

import static org.junit.Assert.assertEquals;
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
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.modules.canvas.generated.NvCanvasTables;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

/**
 * End-to-end Android Views pixel test for {@link NvCanvasAndroidComponent} hosted in
 * {@link NvAndroidPaintView} via {@link NvSceneRenderer}.
 */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public class NvCanvasAndroidComponentTest {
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
        final PackedTable t = s.table(NvCanvasTables.Canvas.KEY, NvCanvasTables.Canvas.WORDS, false);
        s.set(t, 2, NvCanvasTables.Canvas.DRAW_LIST, 12).primary(2, 0);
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
        final NvCanvasAndroidComponent comp = new NvCanvasAndroidComponent();
        final NvSceneRenderer renderer = new NvSceneRenderer(
                context, root, 1f, new NvAndroidComponentRegistry().register(comp));
        final TestResourceHost host = new TestResourceHost();

        host.put(12, DrawList.KIND, fillRectDrawList(0xFF0000FF)); // red in RGBA wire order
        final TestScene f1 = canvasScene(1L);
        renderer.apply(f1.reader(), host);
        final View view = renderer.viewOf(f1.id(2));
        assertTrue("nv.canvas realizes NvAndroidPaintView", view instanceof NvAndroidPaintView);
        assertEquals("canvas paints FlatResource FillRect", Color.RED, sample(view));

        host.bytes.put(12, fillRectDrawList(0xFFFF0000)); // blue in RGBA wire order
        final TestScene f2 = canvasScene(2L);
        f2.setDirty(new int[0]);
        f2.getDirtyResources().add(12);
        renderer.apply(f2.reader(), host);
        assertEquals("dirty draw-list resource rebinds canvas", Color.BLUE, sample(view));

        host.kinds.put(12, Key64.of("nv.res.foreign"));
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

    @Test
    public void singlePointPolylineDrawsRoundDotWithMinimumRadius() {
        final NvCanvasAndroidComponent comp = new NvCanvasAndroidComponent();
        // 2 ops: 1-point polyline width 6 at (8, 8) red + 1-point hairline width 0.2 at (24, 8) blue.
        final ByteBuffer buf = ByteBuffer.allocate(DrawList.HEADER_SIZE + 2 * 24)
                .order(ByteOrder.LITTLE_ENDIAN)
                .putInt(2)
                .putInt(DrawList.OP_STROKE_POLYLINE).putFloat(6f).putInt(0xFF0000FF).putInt(1)
                .putFloat(8f).putFloat(8f)
                .putInt(DrawList.OP_STROKE_POLYLINE).putFloat(0.2f).putInt(0xFFFF0000).putInt(1)
                .putFloat(24f).putFloat(8f);
        buf.flip();

        final Bitmap bmp = Bitmap.createBitmap(64, 32, Bitmap.Config.ARGB_8888);
        final Canvas c = new Canvas(bmp);
        assertEquals(null, comp.draw(c, 64, 32, 2f, buf));
        assertEquals("1-point polyline center painted red at 2x", Color.RED, bmp.getPixel(16, 16));
        assertEquals("outside 1-point polyline dot remains transparent", 0, bmp.getPixel(2, 2));
        final int hairlinePx = bmp.getPixel(48, 16);
        assertTrue(
                "hairline 1-point polyline clamps radius to 0.5dp (1px at 2x), got 0x" + Integer.toHexString(hairlinePx),
                Color.alpha(hairlinePx) >= 180 && Color.blue(hairlinePx) == 255 && Color.red(hairlinePx) == 0);
    }

    @Test
    public void matchesCanonical96x96CrossHostParityMatrix() {
        final ByteBuffer dl = CanonicalParity96x96.buildDrawList();
        assertEquals(CanonicalParity96x96.BYTE_LEN, dl.remaining());

        // 1. Direct NvCanvasAndroidComponent.draw onto 96x96 ARGB_8888 Bitmap.
        final NvCanvasAndroidComponent directComp = new NvCanvasAndroidComponent();
        final Bitmap directBmp = Bitmap.createBitmap(
                CanonicalParity96x96.WIDTH, CanonicalParity96x96.HEIGHT, Bitmap.Config.ARGB_8888);
        assertEquals(
                null,
                directComp.draw(
                        new Canvas(directBmp),
                        CanonicalParity96x96.WIDTH,
                        CanonicalParity96x96.HEIGHT,
                        1f,
                        dl.duplicate()));
        CanonicalParity96x96.verifyParity(directBmp::getPixel);

        // 2. Live Android Views scene (`NvSceneRenderer` -> `NvAndroidPaintView`).
        final Context context = RuntimeEnvironment.getApplication();
        final FrameLayout root = new FrameLayout(context);
        final NvSceneRenderer renderer = new NvSceneRenderer(
                context, root, 1f, new NvAndroidComponentRegistry().register(new NvCanvasAndroidComponent()));
        final TestResourceHost host = new TestResourceHost();
        host.put(19, DrawList.KIND, dl.duplicate());
        final TestScene scene = new TestScene(16, 1L, 2);
        scene.node(2, 1, 0f, 0f, CanonicalParity96x96.WIDTH, CanonicalParity96x96.HEIGHT);
        final PackedTable t = scene.table(NvCanvasTables.Canvas.KEY, NvCanvasTables.Canvas.WORDS, false);
        scene.set(t, 2, NvCanvasTables.Canvas.DRAW_LIST, 19).primary(2, 0);
        renderer.apply(scene.reader(), host);

        final View view = renderer.viewOf(scene.id(2));
        assertTrue(view instanceof NvAndroidPaintView);
        view.measure(
                View.MeasureSpec.makeMeasureSpec(CanonicalParity96x96.WIDTH, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(CanonicalParity96x96.HEIGHT, View.MeasureSpec.EXACTLY));
        view.layout(0, 0, CanonicalParity96x96.WIDTH, CanonicalParity96x96.HEIGHT);
        final Bitmap liveBmp = Bitmap.createBitmap(
                CanonicalParity96x96.WIDTH, CanonicalParity96x96.HEIGHT, Bitmap.Config.ARGB_8888);
        view.draw(new Canvas(liveBmp));
        CanonicalParity96x96.verifyParity(liveBmp::getPixel);
    }
}
