package io.github.nativeview.modules.lottie;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy;
import io.github.nativeview.modules.lottie.generated.NvLottiePolicy;
import io.github.nativeview.modules.lottie.generated.NvLottieTables;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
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
        final int total = NvLottieFormatPolicy.LOTTIE_HEADER_WORDS
                + NvLottieFormatPolicy.LOTTIE_COMP_WORDS
                + NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
        final int[] words = new int[total];
        words[0] = NvLottieFormatPolicy.LOTTIE_ASSET_MAGIC;
        words[1] = NvLottieFormatPolicy.LOTTIE_ASSET_VERSION;
        words[2] = 0x12345678;
        words[3] = 0;
        words[4] = Float.floatToRawIntBits(w);
        words[5] = Float.floatToRawIntBits(h);
        words[6] = Float.floatToRawIntBits(fps);
        words[7] = Float.floatToRawIntBits(ip);
        words[8] = Float.floatToRawIntBits(op);
        words[9] = 1;  // layer_count
        words[15] = 1; // comp_count
        final int cb = NvLottieFormatPolicy.LOTTIE_HEADER_WORDS;
        words[cb] = 0;
        words[cb + 1] = 1;
        final int lb = cb + NvLottieFormatPolicy.LOTTIE_COMP_WORDS;
        words[lb] = NvLottieFormatPolicy.LOTTIE_LAYER_SOLID;
        words[lb + 1] = NvLottieFormatPolicy.LOTTIE_NONE_INDEX;
        words[lb + 2] = Float.floatToRawIntBits(ip);
        words[lb + 3] = Float.floatToRawIntBits(op);
        words[lb + 4] = Float.floatToRawIntBits(0f);
        words[lb + 5] = NvLottieFormatPolicy.LOTTIE_NONE_INDEX;
        words[lb + 6] = NvLottieFormatPolicy.LOTTIE_NONE_INDEX;
        words[lb + 7] = NvLottieFormatPolicy.LOTTIE_NONE_INDEX;
        words[lb + 8] = NvLottieFormatPolicy.LOTTIE_NONE_INDEX;
        words[lb + 9] = NvLottieFormatPolicy.LOTTIE_NONE_INDEX;
        words[lb + 11] = 0xFF33AA55;
        words[lb + 12] = Float.floatToRawIntBits(w);
        words[lb + 13] = Float.floatToRawIntBits(h);
        words[lb + 14] = Float.floatToRawIntBits(1f);

        final ByteBuffer buf = ByteBuffer.allocate(total * 4).order(ByteOrder.LITTLE_ENDIAN);
        for (int word : words) {
            buf.putInt(word);
        }
        return buf.array();
    }

    private static final class RecordingCanvas extends Canvas {
        int drawPathCalls;

        RecordingCanvas(Bitmap bitmap) {
            super(bitmap);
        }

        @Override
        public void drawPath(Path path, Paint paint) {
            drawPathCalls++;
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

        // Advance at 60 fps until ONCE animation completes (30 frames = 0.5s).
        long nowNanos = 1_000_000_000L;
        for (int i = 0; i < 35; i++) {
            nowNanos += 16_666_667L;
            view.stepFrame(nowNanos);
        }
        assertEquals("onComplete must fire exactly once without FrameHost", 1, completions.get());
        assertFalse("ONCE playback must stop at 0 Hz after completion", view.isPlaying());
        assertEquals(30f, view.getCurrentFrame(), 1e-3f);

        // Extra frames after completion do not re-fire onComplete.
        nowNanos += 16_666_667L;
        view.stepFrame(nowNanos);
        assertEquals(1, completions.get());

        // Incrementing playSeq replays the ONCE animation and fires onComplete again.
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

        // Default props allow calling setAsset before setProps.
        view.setAsset(asset);
        assertTrue(view.hasAsset());
        assertTrue(view.isPlaying());

        // Scrubbing pins exact frame and idles at 0 Hz.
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

        // Reduced motion pins poster frame and idles at 0 Hz.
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

        // Invalid bytes clear asset safely.
        view.setAsset(new byte[] {1, 2, 3, 4});
        assertFalse(view.hasAsset());
        assertFalse(view.isPlaying());

        // Null asset clears asset safely.
        view.setAsset(asset);
        assertTrue(view.hasAsset());
        view.setAsset((byte[]) null);
        assertFalse(view.hasAsset());
    }

    @Test
    public void sceneAdapterApplyPropsFiresFrameHostCompleteEvent() {
        final NvLottieView view = new NvLottieView(RuntimeEnvironment.getApplication());
        final byte[] asset = buildSolidAssetBytes(100f, 100f, 60f, 0f, 10f);
        final AtomicInteger hostEvents = new AtomicInteger();
        final AtomicInteger standaloneCompletions = new AtomicInteger();

        final FrameHost fakeHost = new FrameHost() {
            @Override
            public int send(FrameHost.EventWriter writer) {
                hostEvents.incrementAndGet();
                return 0;
            }

            @Override
            public boolean dispatchesSynchronously() {
                return false;
            }

            @Override
            public long pressHit(float x, float y) {
                return 0L;
            }

            @Override
            public int scrollBy(int nodeId, float dx, float dy) {
                return 0;
            }

            @Override
            public ByteBuffer resource(int id) {
                return null;
            }

            @Override
            public Key64 resourceKind() {
                return NvLottieTables.Lottie.ASSET_RESOURCE_KIND;
            }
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
