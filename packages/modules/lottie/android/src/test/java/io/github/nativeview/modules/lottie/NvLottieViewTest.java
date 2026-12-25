package io.github.nativeview.modules.lottie;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.DashPathEffect;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RadialGradient;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.PackedSceneBuilder;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy;
import io.github.nativeview.modules.lottie.generated.NvLottiePolicy;
import io.github.nativeview.modules.lottie.generated.NvLottieTables;
import java.nio.ByteBuffer;
import java.util.concurrent.atomic.AtomicInteger;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34)
public final class NvLottieViewTest {
    private static byte[] buildSolidAssetBytes(float w, float h, float fps, float ip, float op) {
        final V2TestAssetBuilder b = new V2TestAssetBuilder(w, h, fps, ip, op);
        b.addSolidLayer(0xFF33AA55, w, h, 0,
                NvLottieFormatPolicy.LOTTIE_MATTE_NONE, NvLottieFormatPolicy.LOTTIE_NONE_INDEX);
        return b.buildBytes();
    }

    private static final class RecordingCanvas extends Canvas {
        int drawPathCalls;
        int linearGradCalls;
        int radialGradCalls;
        int dashedStrokeCalls;
        int saveLayerCalls;
        int saveLayerWithXfermodeCalls;
        int lastSolidColor;

        RecordingCanvas(Bitmap bitmap) {
            super(bitmap);
        }

        @Override
        public int saveLayer(float left, float top, float right, float bottom, Paint paint) {
            saveLayerCalls++;
            if (paint != null && paint.getXfermode() != null) {
                saveLayerWithXfermodeCalls++;
            }
            return super.saveLayer(left, top, right, bottom, paint);
        }

        @Override
        public void drawPath(Path path, Paint paint) {
            drawPathCalls++;
            if (paint.getShader() instanceof LinearGradient) linearGradCalls++;
            else if (paint.getShader() instanceof RadialGradient) radialGradCalls++;
            else lastSolidColor = paint.getColor();
            if (paint.getPathEffect() instanceof DashPathEffect) dashedStrokeCalls++;
            super.drawPath(path, paint);
        }
    }

    @Test
    public void standalonePlaybackDrawsAndFiresOnCompleteWithoutFrameHost() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final NvLottieView view = new NvLottieView(ctx);
        view.layout(0, 0, 100, 100);

        final AtomicInteger completions = new AtomicInteger();
        view.setOnCompleteListener(completions::incrementAndGet);

        final byte[] asset = buildSolidAssetBytes(100f, 100f, 60f, 0f, 30f);
        final LottieProps once = new LottieProps(
                true,
                NvLottieTables.Values.LottieLoopMode.ONCE,
                NvLottieTables.Values.LottieFit.CONTAIN,
                0,
                1f,
                -1f,
                -1f,
                -1f,
                -1f,
                0);

        view.setProps(once);
        view.setAsset(asset);
        assertTrue(view.hasAsset());
        assertTrue(view.isPlaying());
        assertEquals(0f, view.getCurrentFrame(), 1e-4f);

        final Bitmap bmp = Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888);
        final RecordingCanvas canvas = new RecordingCanvas(bmp);
        view.draw(canvas);
        assertEquals("solid layer must emit one drawPath call", 1, canvas.drawPathCalls);

        long nowNanos = 1_000_000_000L;
        for (int i = 0; i < 35; i++) {
            nowNanos += 16_666_667L;
            view.stepFrame(nowNanos);
        }
        assertEquals("onComplete must fire exactly once without FrameHost", 1, completions.get());
        assertFalse("ONCE playback must stop at 0 Hz after completion", view.isPlaying());
        assertEquals(30f, view.getCurrentFrame(), 1e-3f);

        nowNanos += 16_666_667L;
        view.stepFrame(nowNanos);
        assertEquals(1, completions.get());

        final LottieProps replay = new LottieProps(
                true,
                NvLottieTables.Values.LottieLoopMode.ONCE,
                NvLottieTables.Values.LottieFit.CONTAIN,
                0,
                1f,
                -1f,
                -1f,
                -1f,
                -1f,
                1);
        view.setProps(replay);
        assertTrue(view.isPlaying());
        assertEquals(0f, view.getCurrentFrame(), 1e-4f);
        for (int i = 0; i < 35; i++) {
            nowNanos += 16_666_667L;
            view.stepFrame(nowNanos);
        }
        assertEquals(2, completions.get());
        assertFalse(view.isPlaying());
    }

    @Test
    public void standaloneScrubReducedMotionAndClearAsset() {
        final NvLottieView view = new NvLottieView(RuntimeEnvironment.getApplication());
        final byte[] asset = buildSolidAssetBytes(100f, 100f, 60f, 0f, 30f);

        view.setAsset(asset);
        assertTrue(view.hasAsset());
        assertTrue(view.isPlaying());

        view.setProps(new LottieProps(
                true,
                NvLottieTables.Values.LottieLoopMode.LOOP,
                NvLottieTables.Values.LottieFit.CONTAIN,
                0,
                1f,
                0.5f,
                -1f,
                -1f,
                -1f,
                0));
        assertFalse(view.isPlaying());
        assertEquals(15f, view.getCurrentFrame(), 1e-4f);

        view.setProps(new LottieProps(
                true,
                NvLottieTables.Values.LottieLoopMode.LOOP,
                NvLottieTables.Values.LottieFit.CONTAIN,
                NvLottiePolicy.LOTTIE_FLAG_REDUCED_MOTION,
                1f,
                -1f,
                0f,
                30f,
                12f,
                0));
        assertFalse(view.isPlaying());
        assertEquals(12f, view.getCurrentFrame(), 1e-4f);

        view.setAsset(new byte[] {1, 2, 3, 4});
        assertFalse(view.hasAsset());
        assertFalse(view.isPlaying());

        view.setAsset(asset);
        assertTrue(view.hasAsset());
        view.setAsset((byte[]) null);
        assertFalse(view.hasAsset());
    }

    @Test
    public void v2GradientsDashesMattesSlotsTintAndMarkersRenderOnCanvas() {
        final V2TestAssetBuilder b = new V2TestAssetBuilder(100f, 100f, 60f, 0f, 60f);
        b.addMarker("intro", 10f, 15f);
        final int pos = b.addStaticTrack(50f, 50f);
        final int sz = b.addStaticTrack(60f, 60f);
        final int rad = b.addStaticTrack(0f);
        final int op100 = b.addStaticTrack(100f);
        final int white = b.addStaticTrack(1f, 1f, 1f);
        final int sw = b.addStaticTrack(4f);
        final int primarySlot = b.addSlot("color.primary", NvLottieFormatPolicy.LOTTIE_SLOT_COLOR, white);
        final int slotColor = b.addStaticTrack(0f, 0f, 0f);
        b.bindTrackSlot(slotColor, primarySlot);

        final int grad = b.addStaticGradient(0f, 1f, 0f, 0f, 1f, 1f, 0f, 0f, 1f, 1f);
        final int gStart = b.addStaticTrack(20f, 50f);
        final int gEnd = b.addStaticTrack(80f, 50f);
        final int hlLen = b.addStaticTrack(50f);
        final int hlAng = b.addStaticTrack(45f);
        final int dashLen = b.addStaticTrack(8f);
        final int firstDash = b.addDash(NvLottieFormatPolicy.LOTTIE_DASH_LENGTH, dashLen);

        // Layer 0: matte source.
        final int s0 = b.addShapeRect(pos, sz, rad);
        b.addShapeFill(white, op100, 1);
        final int matteSrc = b.addShapeLayer(
                s0, 2, NvLottieFormatPolicy.LOTTIE_NONE_INDEX, op100,
                NvLottieFormatPolicy.LOTTIE_LAYER_FLAG_MATTE_SOURCE,
                NvLottieFormatPolicy.LOTTIE_MATTE_NONE,
                NvLottieFormatPolicy.LOTTIE_NONE_INDEX);

        // Layer 1: matted off-center radial gradient fill (API 31+ two-point) + dashed linear gradient stroke + slot-bound fill.
        final int s1 = b.addShapeRect(pos, sz, rad);
        b.addShapeGradFill(
                gStart, gEnd, op100,
                hlLen, hlAng,
                grad, NvLottieFormatPolicy.LOTTIE_GRADIENT_RADIAL, 1);
        b.addShapeGradStroke(
                gStart, gEnd, op100, sw, NvLottieFormatPolicy.LOTTIE_NONE_INDEX,
                NvLottieFormatPolicy.LOTTIE_NONE_INDEX, NvLottieFormatPolicy.LOTTIE_NONE_INDEX,
                grad, firstDash, 1, false);
        b.addShapeFill(slotColor, op100, 1);
        b.addShapeLayer(
                s1, 4, NvLottieFormatPolicy.LOTTIE_NONE_INDEX, op100, 0,
                NvLottieFormatPolicy.LOTTIE_MATTE_ALPHA, matteSrc);

        final NvLottieView view = new NvLottieView(RuntimeEnvironment.getApplication());
        view.layout(0, 0, 100, 100);
        view.setProps(new LottieProps(
                true, NvLottieTables.Values.LottieLoopMode.ONCE, NvLottieTables.Values.LottieFit.CONTAIN,
                0, 1f, -1f, -1f, -1f, -1f, 0));
        view.setAsset(b.buildBytes());

        final float[] intro = view.findMarker("intro");
        assertNotNull(intro);
        assertEquals(10f, intro[0], 1e-4f);
        assertEquals(25f, intro[1], 1e-4f);
        assertTrue(view.playMarker("intro"));
        assertEquals(10f, view.getCurrentFrame(), 1e-4f);
        assertFalse(view.playMarker("nonexistent"));

        view.setTintRgba(Rgba.pack(10, 200, 30, 255));
        view.setSlotOverrides(new LottiePlayback.SlotOverridesBuilder()
                .withColor("color.primary", Rgba.pack(12, 34, 56, 255))
                .buildBytes());
        view.setMirrorX(true);

        final Bitmap bmp = Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888);
        final RecordingCanvas canvas = new RecordingCanvas(bmp);
        view.draw(canvas);

        assertEquals(1, canvas.linearGradCalls);
        assertEquals(1, canvas.radialGradCalls);
        assertEquals(1, canvas.dashedStrokeCalls);
        assertEquals(2, canvas.saveLayerCalls); // BeginMatte + BeginMatteMask
        assertEquals(1, canvas.saveLayerWithXfermodeCalls);
        assertEquals(4, canvas.drawPathCalls); // slot fill + linear grad stroke + radial grad fill + matte mask fill
    }

    @Test
    public void sceneComponentResolvesSlotsTintInheritedTypographyAndRtl() {
        final V2TestAssetBuilder b = new V2TestAssetBuilder(100f, 100f, 60f, 0f, 30f);
        final int pos = b.addStaticTrack(25f, 50f);
        final int sz = b.addStaticTrack(20f, 20f);
        final int rad = b.addStaticTrack(0f);
        final int op = b.addStaticTrack(100f);
        final int baseColor = b.addStaticTrack(0f, 0f, 0f);
        final int slot = b.addSlot("color.primary", NvLottieFormatPolicy.LOTTIE_SLOT_COLOR, baseColor);
        b.bindTrackSlot(baseColor, slot);
        final int s0 = b.addShapeRect(pos, sz, rad);
        b.addShapeFill(baseColor, op, 1);
        b.addShapeLayer(s0, 2, NvLottieFormatPolicy.LOTTIE_NONE_INDEX, op, 0,
                NvLottieFormatPolicy.LOTTIE_MATTE_NONE, NvLottieFormatPolicy.LOTTIE_NONE_INDEX);
        final byte[] asset = b.buildBytes();
        final byte[] slots = new LottiePlayback.SlotOverridesBuilder()
                .withColor("color.primary", Rgba.pack(99, 88, 77, 255))
                .buildBytes();

        final NvLottieAndroidComponent comp = new NvLottieAndroidComponent();
        assertTrue(comp.watchesTypography());

        final int ancestorColor = Rgba.pack(10, 180, 220, 255);
        final PackedSceneBuilder psb = new PackedSceneBuilder(8, 1L, 1);
        psb.node(2, 1, 0f, 0f, 100f, 100f);
        psb.layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL);
        final PackedTable typo = psb.table(NvTables.Typography.KEY, 0, NvTables.Typography.WORDS, false);
        typo.set(1, NvTables.Typography.COLOR, ancestorColor);
        final PackedTable lottie = psb.table(NvLottieTables.Lottie.KEY, 1, NvLottieTables.Lottie.WORDS, false);
        lottie.set(2, NvLottieTables.Lottie.ASSET, 10)
                .set(2, NvLottieTables.Lottie.PLAYING, 0)
                .set(2, NvLottieTables.Lottie.LOOP_MODE, NvLottieTables.Values.LottieLoopMode.LOOP)
                .set(2, NvLottieTables.Lottie.FIT, NvLottieTables.Values.LottieFit.CONTAIN)
                .set(2, NvLottieTables.Lottie.LOTTIE_FLAGS,
                        NvLottiePolicy.LOTTIE_FLAG_INHERIT_TEXT_COLOR
                                | NvLottiePolicy.LOTTIE_FLAG_MIRROR_DIRECTIONAL)
                .set(2, NvLottieTables.Lottie.SPEED, 1f)
                .set(2, NvLottieTables.Lottie.PROGRESS, 0f)
                .set(2, NvLottieTables.Lottie.START_FRAME, -1f)
                .set(2, NvLottieTables.Lottie.END_FRAME, -1f)
                .set(2, NvLottieTables.Lottie.REDUCED_MOTION_FRAME, -1f);

        final Key64[] lastKind = {Key64.ZERO};
        final FrameHost fakeHost = new FrameHost() {
            @Override public int send(FrameHost.EventWriter writer) { return 0; }
            @Override public boolean dispatchesSynchronously() { return false; }
            @Override public long pressHit(float x, float y) { return 0L; }
            @Override public int scrollBy(int nodeId, float dx, float dy) { return 0; }
            @Override public ByteBuffer resource(int id) {
                if (id == 10) { lastKind[0] = NvLottieTables.Lottie.ASSET_RESOURCE_KIND; return ByteBuffer.wrap(asset); }
                if (id == 20) { lastKind[0] = NvLottieTables.Lottie.SLOTS_RESOURCE_KIND; return ByteBuffer.wrap(slots); }
                return null;
            }
            @Override public Key64 resourceKind() { return lastKind[0]; }
        };

        final SceneReader reader = psb.attach(new SceneReader());
        final int nodeId = reader.nodeId(2);
        final NvLottieView view = (NvLottieView) comp.mount(
                RuntimeEnvironment.getApplication(),
                nodeId,
                0,
                reader,
                reader.findTable(NvLottieTables.Lottie.KEY),
                fakeHost,
                1f);
        view.layout(0, 0, 100, 100);
        final RecordingCanvas c1 = new RecordingCanvas(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888));
        view.draw(c1);
        assertEquals("inherited Typography::color must color primary slot", Rgba.toArgb(ancestorColor), c1.lastSolidColor);

        // Now attach explicit SLOTS resource -> overrides inherited Typography::color.
        lottie.set(2, NvLottieTables.Lottie.SLOTS, 20);
        final SceneReader reader2 = psb.frame(2L, 1).attach(new SceneReader());
        comp.sync(view, nodeId, reader2, reader2.findTable(NvLottieTables.Lottie.KEY), fakeHost, 1f, true);
        final RecordingCanvas c2 = new RecordingCanvas(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888));
        view.draw(c2);
        assertEquals("NVLS slot override must beat inherited text color", Rgba.toArgb(Rgba.pack(99, 88, 77, 255)), c2.lastSolidColor);
    }

    @Test
    public void sceneAdapterApplyPropsFiresFrameHostCompleteEvent() {
        final NvLottieView view = new NvLottieView(RuntimeEnvironment.getApplication());
        final byte[] asset = buildSolidAssetBytes(100f, 100f, 60f, 0f, 10f);
        final AtomicInteger hostEvents = new AtomicInteger();
        final AtomicInteger standaloneCompletions = new AtomicInteger();

        final FrameHost fakeHost = new FrameHost() {
            @Override public int send(FrameHost.EventWriter writer) { hostEvents.incrementAndGet(); return 0; }
            @Override public boolean dispatchesSynchronously() { return false; }
            @Override public long pressHit(float x, float y) { return 0L; }
            @Override public int scrollBy(int nodeId, float dx, float dy) { return 0; }
            @Override public ByteBuffer resource(int id) { return null; }
            @Override public Key64 resourceKind() { return NvLottieTables.Lottie.ASSET_RESOURCE_KIND; }
        };

        final LottieProps once = new LottieProps(
                7,
                true,
                NvLottieTables.Values.LottieLoopMode.ONCE,
                NvLottieTables.Values.LottieFit.CONTAIN,
                0,
                1f,
                -1f,
                -1f,
                -1f,
                -1f,
                0);
        view.setOnCompleteListener(standaloneCompletions::incrementAndGet);
        view.applyProps(42, fakeHost, once, ByteBuffer.wrap(asset), true);
        assertTrue(view.hasAsset());

        long nowNanos = 1_000_000_000L;
        for (int i = 0; i < 15; i++) {
            nowNanos += 16_666_667L;
            view.stepFrame(nowNanos);
        }
        assertEquals(1, hostEvents.get());
        assertEquals(1, standaloneCompletions.get());
    }
}
