package io.github.nativeview.modules.lottie;

import org.junit.jupiter.api.Test;

import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy;
import io.github.nativeview.modules.lottie.generated.NvLottiePolicy;
import io.github.nativeview.modules.lottie.generated.NvLottieTables;

import static org.junit.jupiter.api.Assertions.*;

final class LottieEvaluatorTest {
    private static int[] buildSolidAssetWords(float w, float h, float fps, float ip, float op) {
        // 1 comp, 1 solid layer, 0 shapes, 0 tracks, 0 kfs, 0 path kfs, 0 floats
        final int total = NvLottieFormatPolicy.LOTTIE_HEADER_WORDS
                + NvLottieFormatPolicy.LOTTIE_COMP_WORDS
                + NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
        final int[] words = new int[total];
        words[0] = NvLottieFormatPolicy.LOTTIE_ASSET_MAGIC;
        words[1] = NvLottieFormatPolicy.LOTTIE_ASSET_VERSION;
        words[2] = 12345;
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
        words[lb + 11] = 0xFF33AA55; // solid rgba
        words[lb + 12] = Float.floatToRawIntBits(w);
        words[lb + 13] = Float.floatToRawIntBits(h);
        words[lb + 14] = Float.floatToRawIntBits(1f);
        return words;
    }

    @Test
    void playbackOnceAndReducedMotionIdleAtZeroHz() {
        final int[] words = buildSolidAssetWords(100f, 100f, 60f, 0f, 30f);
        final LottiePlayback.Header h = new LottiePlayback.Header();
        assertTrue(LottiePlayback.parseHeader(words, h));

        final LottiePlayback pb = new LottiePlayback();
        final LottieProps once = new LottieProps(
                1, true, NvLottieTables.Values.LottieLoopMode.ONCE,
                NvLottieTables.Values.LottieFit.CONTAIN, 0, 1f, -1f, -1f, -1f, -1f, 0);
        assertTrue(pb.wantsTick(once, h, false));
        for (int i = 0; i < 40; i++) {
            pb.step(once, h, 1f / 60f, false);
            if (!pb.active) break;
        }
        assertFalse(pb.active);
        assertFalse(pb.wantsTick(once, h, false));

        final LottieProps rm = new LottieProps(
                1, true, NvLottieTables.Values.LottieLoopMode.LOOP,
                NvLottieTables.Values.LottieFit.CONTAIN, NvLottiePolicy.LOTTIE_FLAG_REDUCED_MOTION,
                1f, -1f, 0f, 30f, 12f, 0);
        assertFalse(pb.wantsTick(rm, h, false));
        pb.step(rm, h, 0.016f, false);
        assertEquals(12f, pb.frame, 1e-4f);
        assertFalse(pb.active);

        final LottieEvaluator eval = new LottieEvaluator();
        eval.evaluateFrame(words, h, pb.frame);
        assertEquals(1, eval.cmdCount);
        assertFalse(eval.cmdIsStroke[0]);
    }
}
