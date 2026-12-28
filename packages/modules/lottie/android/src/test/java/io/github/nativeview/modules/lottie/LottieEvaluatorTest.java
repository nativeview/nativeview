package io.github.nativeview.modules.lottie;

import org.junit.jupiter.api.Test;

import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy;
import io.github.nativeview.modules.lottie.generated.NvLottiePolicy;
import io.github.nativeview.modules.lottie.generated.NvLottieTables;

import static org.junit.jupiter.api.Assertions.*;

final class LottieEvaluatorTest {
    private static int[] buildSolidAssetWords(float w, float h, float fps, float ip, float op) {
        final V2TestAssetBuilder b = new V2TestAssetBuilder(w, h, fps, ip, op);
        b.addSolidLayer(0xFF33AA55, w, h, 0,
                NvLottieFormatPolicy.LOTTIE_MATTE_NONE, NvLottieFormatPolicy.LOTTIE_NONE_INDEX);
        return b.buildWords();
    }

    @Test
    void playbackOnceAndReducedMotionIdleAtZeroHz() {
        final int[] words = buildSolidAssetWords(100f, 100f, 60f, 0f, 30f);
        final LottiePlayback.Header h = new LottiePlayback.Header();
        assertTrue(LottiePlayback.parseHeader(words, h));

        // v1 header must be rejected.
        final int[] v1Words = words.clone();
        v1Words[1] = 1;
        assertFalse(LottiePlayback.parseHeader(v1Words, new LottiePlayback.Header()));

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
        assertEquals(LottieEvaluator.CMD_FILL, eval.cmdKind[0]);
    }

    @Test
    void markersUnsignedBinarySearchFindsAndMissesCleanly() {
        final V2TestAssetBuilder b = new V2TestAssetBuilder(100f, 100f, 60f, 0f, 60f);
        b.addMarker("idle", 0f, 20f);
        b.addMarker("action", 20f, 40f);
        // Signed-negative long (high bit set) exercises unsigned 64-bit ordering.
        final long highBitKey = 0xF000_0000_0000_0001L;
        final long lowBitKey = 0x0000_0000_0000_0005L;
        b.addMarker(highBitKey, 5f, 10f);
        b.addMarker(lowBitKey, 40f, 15f);
        b.addSolidLayer(0xFFFFFFFF, 100f, 100f, 0,
                NvLottieFormatPolicy.LOTTIE_MATTE_NONE, NvLottieFormatPolicy.LOTTIE_NONE_INDEX);

        final int[] words = b.buildWords();
        final LottiePlayback.Header h = new LottiePlayback.Header();
        assertTrue(LottiePlayback.parseHeader(words, h));
        assertEquals(4, h.markerCount);

        final float[] scratch = new float[2];
        assertTrue(LottiePlayback.findMarker(words, h, Key64.of("idle").value(), scratch));
        assertEquals(0f, scratch[0], 1e-4f);
        assertEquals(20f, scratch[1], 1e-4f);

        final float[] action = LottiePlayback.findMarker(words, h, "action");
        assertNotNull(action);
        assertEquals(20f, action[0], 1e-4f);
        assertEquals(60f, action[1], 1e-4f);

        assertTrue(LottiePlayback.findMarker(words, h, highBitKey, scratch));
        assertEquals(5f, scratch[0], 1e-4f);
        assertEquals(15f, scratch[1], 1e-4f);

        assertTrue(LottiePlayback.findMarker(words, h, lowBitKey, scratch));
        assertEquals(40f, scratch[0], 1e-4f);
        assertEquals(55f, scratch[1], 1e-4f);

        assertNull(LottiePlayback.findMarker(words, h, "missing"));
    }

    @Test
    void slotOverridesValidationAndResolutionPriority() {
        final V2TestAssetBuilder b = new V2TestAssetBuilder(100f, 100f, 60f, 0f, 60f);
        final int pos = b.addStaticTrack(50f, 50f);
        final int sz = b.addStaticTrack(40f, 40f);
        final int rad = b.addStaticTrack(0f);
        final int op = b.addStaticTrack(100f);

        // Slot default track (green) differs from inline track (blue) to verify defaultTrack fallback.
        final int slotDefaultColor = b.addStaticTrack(0f, 1f, 0f, 1f);
        final int primarySlot = b.addSlot("color.primary", NvLottieFormatPolicy.LOTTIE_SLOT_COLOR, slotDefaultColor);
        final int inlineColor = b.addStaticTrack(0f, 0f, 1f);
        b.bindTrackSlot(inlineColor, primarySlot);

        // Slot with NONE defaultTrack falls back to inline width (4.0).
        final int widthSlot = b.addSlot(
                "style.outline.width", NvLottieFormatPolicy.LOTTIE_SLOT_SCALAR, NvLottieFormatPolicy.LOTTIE_NONE_INDEX);
        final int inlineWidth = b.addStaticTrack(4f);
        b.bindTrackSlot(inlineWidth, widthSlot);

        final int firstShape = b.addShapeRect(pos, sz, rad);
        b.addShapeFill(inlineColor, op, 1);
        b.addShapeStroke(inlineColor, op, inlineWidth, NvLottieFormatPolicy.LOTTIE_NONE_INDEX, 0, 0);
        b.addShapeLayer(firstShape, 3, NvLottieFormatPolicy.LOTTIE_NONE_INDEX, op, 0,
                NvLottieFormatPolicy.LOTTIE_MATTE_NONE, NvLottieFormatPolicy.LOTTIE_NONE_INDEX);

        final int[] words = b.buildWords();
        final LottiePlayback.Header h = new LottiePlayback.Header();
        assertTrue(LottiePlayback.parseHeader(words, h));
        final LottieEvaluator eval = new LottieEvaluator();

        // 1. No runtime slots and no primaryColor -> resolves asset slot defaultTrack (green) and inline width (4.0).
        eval.evaluateFrame(words, h, 0f, null, false, 0, false);
        assertEquals(2, eval.cmdCount);
        assertEquals(LottieEvaluator.CMD_STROKE, eval.cmdKind[0]);
        assertEquals(LottieEvaluator.CMD_FILL, eval.cmdKind[1]);
        assertEquals(0xFF00FF00, eval.cmdArgb[1]);
        assertEquals(4f, eval.cmdStrokeWidth[0], 1e-3f);

        // 2. Fallback primaryColor overrides color.primary when not in NVLS.
        final int tintRgba = Rgba.pack(200, 100, 50, 255);
        eval.evaluateFrame(words, h, 0f, null, true, tintRgba, false);
        assertEquals(Rgba.toArgb(tintRgba), eval.cmdArgb[1]);

        // 3. Runtime NVLS overrides win over primaryColor and inline tracks, preserving color alpha!
        final int[] slotWords = new LottiePlayback.SlotOverridesBuilder()
                .withColor("color.primary", Rgba.pack(255, 64, 32, 128))
                .withScalar("style.outline.width", 10f)
                .buildWords();
        assertTrue(LottiePlayback.validateSlotWords(slotWords));

        eval.evaluateFrame(words, h, 0f, slotWords, true, tintRgba, false);
        assertEquals(0x80FF4020, eval.cmdArgb[1]);
        assertEquals(10f, eval.cmdStrokeWidth[0], 1e-3f);

        // Validator rejects unsorted keys and wrong magic/version.
        final int[] badMagic = slotWords.clone();
        badMagic[0] = 0x11111111;
        assertFalse(LottiePlayback.validateSlotWords(badMagic));

        final int[] badOrder = slotWords.clone();
        for (int i = 0; i < NvLottieFormatPolicy.LOTTIE_SLOTS_ENTRY_WORDS; i++) {
            final int a = NvLottieFormatPolicy.LOTTIE_SLOTS_HEADER_WORDS + i;
            final int c = a + NvLottieFormatPolicy.LOTTIE_SLOTS_ENTRY_WORDS;
            final int tmp = badOrder[a];
            badOrder[a] = badOrder[c];
            badOrder[c] = tmp;
        }
        assertFalse(LottiePlayback.validateSlotWords(badOrder));
    }

    @Test
    void gradientsDashesTrackMattesAndRtlMirroringMatchV2Spec() {
        final V2TestAssetBuilder b = new V2TestAssetBuilder(120f, 120f, 60f, 0f, 60f);
        final int posZero = b.addStaticTrack(0f, 0f);
        final int sz80 = b.addStaticTrack(80f, 80f);
        final int sz30 = b.addStaticTrack(30f, 30f);
        final int rad0 = b.addStaticTrack(0f);
        final int op100 = b.addStaticTrack(100f);
        final int op50 = b.addStaticTrack(50f);
        final int white = b.addStaticTrack(1f, 1f, 1f);
        final int red = b.addStaticTrack(1f, 0f, 0f);
        final int sw3 = b.addStaticTrack(3f);

        // Keyframed radial gradient: red->blue at t=0, green->yellow (alpha 1.0) at t=60.
        final int radGrad = b.addKeyframedGradient(
                2,
                new float[] {0f, 60f},
                new float[][] {
                        {0f, 1f, 0f, 0f, 1f, 1f, 0f, 0f, 1f, 0.5f},
                        {0f, 0f, 1f, 0f, 1f, 1f, 1f, 1f, 0f, 1.0f}
                });
        // Static linear gradient for gradient stroke.
        final int linGrad = b.addStaticGradient(
                0f, 1f, 0f, 0f, 1f,
                1f, 0f, 0f, 1f, 1f);

        final int gStart = b.addStaticTrack(0f, 0f);
        final int gEnd = b.addStaticTrack(50f, 0f);
        final int hlLen = b.addStaticTrack(50f);
        final int hlAng = b.addStaticTrack(90f);

        // Odd single-item dash [6] -> must duplicate to [6, 6]; plus animated dash offset 0->12.
        final int dashLen = b.addStaticTrack(6f);
        final int firstDash = b.addDash(NvLottieFormatPolicy.LOTTIE_DASH_LENGTH, dashLen);
        final int dashOff = b.addKeyframedTrack(1, new float[] {0f, 60f}, new float[][] {{0f}, {12f}});

        // Layer 0: Matte source (td=1, MATTE_SOURCE) at (60, 60).
        final int layer0Pos = b.addStaticTrack(60f, 60f);
        final int s0 = b.addShapeRect(posZero, sz80, rad0);
        b.addShapeFill(white, op100, 1);
        final int matteSrcLayer = b.addShapeLayer(
                s0, 2, layer0Pos, op100,
                NvLottieFormatPolicy.LOTTIE_LAYER_FLAG_MATTE_SOURCE,
                NvLottieFormatPolicy.LOTTIE_MATTE_NONE,
                NvLottieFormatPolicy.LOTTIE_NONE_INDEX);

        // Layer 1: Matted content (AlphaInverted matte -> layer 0) at (60, 60) with opacity 50%
        // and radial gradient fill. Matte source must still evaluate with parentOp = 1.0 (alpha 255)!
        final int s1 = b.addShapeRect(posZero, sz80, rad0);
        b.addShapeGradFill(gStart, gEnd, op100, hlLen, hlAng, radGrad, NvLottieFormatPolicy.LOTTIE_GRADIENT_RADIAL, 1);
        b.addShapeLayer(
                s1, 2, layer0Pos, op50, 0,
                NvLottieFormatPolicy.LOTTIE_MATTE_ALPHA_INVERTED,
                matteSrcLayer);

        // Layer 2: Bottom layer at (30, 60) with solid fill + dashed linear gradient stroke.
        final int layer2Pos = b.addStaticTrack(30f, 60f);
        final int s2 = b.addShapeRect(posZero, sz30, rad0);
        b.addShapeFill(red, op100, 1);
        b.addShapeGradStroke(
                gStart, gEnd, op100, sw3, dashOff,
                NvLottieFormatPolicy.LOTTIE_NONE_INDEX, NvLottieFormatPolicy.LOTTIE_NONE_INDEX,
                linGrad, firstDash, 1, false);
        b.addShapeLayer(
                s2, 3, layer2Pos, op100, 0,
                NvLottieFormatPolicy.LOTTIE_MATTE_NONE,
                NvLottieFormatPolicy.LOTTIE_NONE_INDEX);

        final int[] words = b.buildWords();
        final LottiePlayback.Header h = new LottiePlayback.Header();
        assertTrue(LottiePlayback.parseHeader(words, h));
        final LottieEvaluator eval = new LottieEvaluator();

        // Evaluate midpoint frame 30 with mirrorX = true.
        eval.evaluateFrame(words, h, 30f, null, false, 0, true);

        // Expected order (painter's order: layer 2, then layer 1 matted by layer 0; layer 0 NOT standalone):
        // [0] Layer 2: CMD_GRAD_STROKE (linear, dashed [6, 6], offset 6)
        // [1] Layer 2: CMD_FILL (mirrored center x = 120 - 30 = 90)
        // [2] Layer 1: CMD_BEGIN_MATTE
        // [3] Layer 1: CMD_GRAD_FILL (radial, focal=(60, 85), mirrored end=(10, 60), opacity 0.5)
        // [4] Layer 1: CMD_BEGIN_MATTE_MASK (inverted = true)
        // [5] Layer 0 (matte source): CMD_FILL (alpha 255, NOT attenuated by layer 1's 50% opacity)
        // [6] Layer 1: CMD_END_MATTE
        assertEquals(7, eval.cmdCount);
        assertEquals(LottieEvaluator.CMD_GRAD_STROKE, eval.cmdKind[0]);
        assertFalse(eval.cmdGradRadial[0]);
        assertEquals(3f, eval.cmdStrokeWidth[0], 1e-3f); // positive width under mirrorX!
        assertEquals(2, eval.cmdDashEnd[0] - eval.cmdDashStart[0]);
        assertEquals(6f, eval.dashFloats[eval.cmdDashStart[0]], 1e-3f);
        assertEquals(6f, eval.dashFloats[eval.cmdDashStart[0] + 1], 1e-3f);
        assertEquals(6f, eval.cmdDashOffset[0], 1e-3f);

        // Layer 2 mirrored fill center X = 90.
        assertEquals(LottieEvaluator.CMD_FILL, eval.cmdKind[1]);
        float sumX = 0f;
        int ptCnt = 0;
        for (int k = eval.cmdStart[1]; k < eval.cmdEnd[1]; k++) {
            final byte pk = eval.pathCmds.kinds[k];
            if (pk == LottieGeometry.CMD_MOVE || pk == LottieGeometry.CMD_LINE) {
                sumX += eval.pathCmds.coords[k * 6];
                ptCnt++;
            }
        }
        assertEquals(90f, sumX / ptCnt, 1e-2f);

        // Matte sequence.
        assertEquals(LottieEvaluator.CMD_BEGIN_MATTE, eval.cmdKind[2]);
        assertEquals(LottieEvaluator.CMD_GRAD_FILL, eval.cmdKind[3]);
        assertTrue(eval.cmdGradRadial[3]);
        assertEquals(60f, eval.cmdGradX0[3], 1e-3f);
        assertEquals(60f, eval.cmdGradY0[3], 1e-3f);
        assertEquals(10f, eval.cmdGradX1[3], 1e-3f); // mirrored: 120 - 110 = 10
        assertEquals(60f, eval.cmdGradFx[3], 1e-3f);
        assertEquals(85f, eval.cmdGradFy[3], 1e-3f); // 60 + 50 * 0.5 * sin(90deg) = 85

        // Keyframed radial stops at frame 30 with layer opacity 0.5:
        // stop 0: rgb=(128,128,0), a = 1.0 * 0.5 * 255 ≈ 128
        // stop 1: a = 0.75 * 0.5 * 255 ≈ 96
        assertEquals(2, eval.cmdStopEnd[3] - eval.cmdStopStart[3]);
        final int stop0 = eval.gradStopArgb[eval.cmdStopStart[3]];
        final int stop1 = eval.gradStopArgb[eval.cmdStopStart[3] + 1];
        assertTrue(Math.abs(((stop0 >>> 24) & 0xFF) - 128) <= 2);
        assertTrue(Math.abs(((stop0 >>> 16) & 0xFF) - 128) <= 2);
        assertTrue(Math.abs(((stop0 >>> 8) & 0xFF) - 128) <= 2);
        assertTrue(Math.abs(((stop1 >>> 24) & 0xFF) - 96) <= 2);

        assertEquals(LottieEvaluator.CMD_BEGIN_MATTE_MASK, eval.cmdKind[4]);
        assertTrue(eval.cmdMatteInverted[4]);
        assertEquals(LottieEvaluator.CMD_FILL, eval.cmdKind[5]);
        assertEquals(255, (eval.cmdArgb[5] >>> 24) & 0xFF);
        assertEquals(LottieEvaluator.CMD_END_MATTE, eval.cmdKind[6]);
    }

    @Test
    void adversarialValidationSlotKindRadialClampAndReducedMotionBounds() {
        // P0-1: Crafted GROUP_START with childCount = 0xFFFF_FFFE (-2) rejected and safe if evaluated directly.
        final V2TestAssetBuilder badGroup = new V2TestAssetBuilder(100f, 100f, 60f, 0f, 60f);
        final int none = NvLottieFormatPolicy.LOTTIE_NONE_INDEX;
        badGroup.shapes.add(new int[] {
                NvLottieFormatPolicy.LOTTIE_SHAPE_GROUP_START, none, none, none, none, none, none, none,
                0xFFFF_FFFE, 0, 0, 0
        });
        badGroup.shapes.add(new int[] {
                NvLottieFormatPolicy.LOTTIE_SHAPE_GROUP_END, none, none, none, none, none, none, none,
                0, 0, 0, 0
        });
        badGroup.addShapeLayer(0, 2, none, none, 0, NvLottieFormatPolicy.LOTTIE_MATTE_NONE, none);
        final int[] badGroupWords = badGroup.buildWords();
        assertFalse(LottiePlayback.parseHeader(badGroupWords, new LottiePlayback.Header()));

        // Direct evaluator defense-in-depth must not loop on corrupt childCount.
        final LottiePlayback.Header manualH = new LottiePlayback.Header();
        manualH.width = 100f; manualH.height = 100f; manualH.fps = 60f; manualH.outFrame = 60f;
        manualH.compCount = 1; manualH.layerCount = 1; manualH.shapeCount = 2;
        manualH.offComps = NvLottieFormatPolicy.LOTTIE_HEADER_WORDS;
        manualH.offLayers = manualH.offComps + NvLottieFormatPolicy.LOTTIE_COMP_WORDS;
        manualH.offShapes = manualH.offLayers + NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
        final LottieEvaluator safeEval = new LottieEvaluator();
        safeEval.evaluateFrame(badGroupWords, manualH, 0f);
        assertEquals(0, safeEval.cmdCount);

        // P1-6: Mismatched NVLS slot kind (SCALAR on COLOR slot) ignored; VEC4 supplies alpha.
        final V2TestAssetBuilder slotB = new V2TestAssetBuilder(100f, 100f, 60f, 0f, 60f);
        final int pos = slotB.addStaticTrack(50f, 50f);
        final int sz = slotB.addStaticTrack(40f, 40f);
        final int rad = slotB.addStaticTrack(0f);
        final int op = slotB.addStaticTrack(100f);
        final int green = slotB.addStaticTrack(0f, 1f, 0f, 1f);
        final int primarySlot = slotB.addSlot("color.primary", NvLottieFormatPolicy.LOTTIE_SLOT_COLOR, green);
        final int inlineCol = slotB.addStaticTrack(1f, 0f, 0f);
        slotB.bindTrackSlot(inlineCol, primarySlot);
        final int s0 = slotB.addShapeRect(pos, sz, rad);
        slotB.addShapeFill(inlineCol, op, 1);
        slotB.addShapeLayer(s0, 2, none, op, 0, NvLottieFormatPolicy.LOTTIE_MATTE_NONE, none);
        final int[] slotAssetWords = slotB.buildWords();
        final LottiePlayback.Header slotH = new LottiePlayback.Header();
        assertTrue(LottiePlayback.parseHeader(slotAssetWords, slotH));

        final int[] scalarOverride = new LottiePlayback.SlotOverridesBuilder()
                .withScalar("color.primary", 0.5f)
                .buildWords();
        safeEval.evaluateFrame(slotAssetWords, slotH, 0f, scalarOverride, false, 0, false);
        assertEquals(1, safeEval.cmdCount);
        assertEquals(0xFF00FF00, safeEval.cmdArgb[0]);

        final int[] vec4Override = new LottiePlayback.SlotOverridesBuilder()
                .withVec4("color.primary", 0f, 0f, 1f, 0.5f)
                .buildWords();
        safeEval.evaluateFrame(slotAssetWords, slotH, 0f, vec4Override, false, 0, false);
        assertEquals(1, safeEval.cmdCount);
        assertEquals(0x800000FF, safeEval.cmdArgb[0]);

        // P1-7: Non-uniform scale clamps post-transform radial focal inside 0.99 * radius.
        final V2TestAssetBuilder radB = new V2TestAssetBuilder(100f, 100f, 60f, 0f, 60f);
        final int rPos = radB.addStaticTrack(0f, 0f);
        final int rSz = radB.addStaticTrack(40f, 40f);
        final int rRad = radB.addStaticTrack(0f);
        final int rOp = radB.addStaticTrack(100f);
        final int gS = radB.addStaticTrack(0f, 0f);
        final int gE = radB.addStaticTrack(10f, 0f);
        final int hlL = radB.addStaticTrack(50f);
        final int hlA = radB.addStaticTrack(90f);
        final int nuScale = radB.addStaticTrack(100f, 1000f);
        final int gid = radB.addStaticGradient(0f, 1f, 0f, 0f, 1f, 1f, 0f, 0f, 1f, 1f);
        radB.shapes.add(new int[] {
                NvLottieFormatPolicy.LOTTIE_SHAPE_GROUP_START, none, none, nuScale, none, none, none, none,
                2, 0, 0, 0
        });
        radB.addShapeRect(rPos, rSz, rRad);
        radB.addShapeGradFill(gS, gE, rOp, hlL, hlA, gid, NvLottieFormatPolicy.LOTTIE_GRADIENT_RADIAL, 1);
        radB.shapes.add(new int[] {
                NvLottieFormatPolicy.LOTTIE_SHAPE_GROUP_END, none, none, none, none, none, none, none,
                0, 0, 0, 0
        });
        radB.addShapeLayer(0, 4, none, rOp, 0, NvLottieFormatPolicy.LOTTIE_MATTE_NONE, none);
        final int[] radWords = radB.buildWords();
        final LottiePlayback.Header radH = new LottiePlayback.Header();
        assertTrue(LottiePlayback.parseHeader(radWords, radH));
        safeEval.evaluateFrame(radWords, radH, 0f);
        assertEquals(1, safeEval.cmdCount);
        final float rr = (float) Math.hypot(
                safeEval.cmdGradX1[0] - safeEval.cmdGradX0[0],
                safeEval.cmdGradY1[0] - safeEval.cmdGradY0[0]);
        final float fd = (float) Math.hypot(
                safeEval.cmdGradFx[0] - safeEval.cmdGradX0[0],
                safeEval.cmdGradFy[0] - safeEval.cmdGradY0[0]);
        assertEquals(10f, rr, 1e-3f);
        assertTrue(fd <= 0.99f * rr + 1e-4f && fd > 9.8f);

        // P1-9: Explicit reducedMotionFrame clamps to [inFrame, outFrame], not [segStart, segEnd].
        final LottiePlayback pb = new LottiePlayback();
        final LottieProps rmOutsideSeg = new LottieProps(
                1, true, NvLottieTables.Values.LottieLoopMode.LOOP,
                NvLottieTables.Values.LottieFit.CONTAIN, NvLottiePolicy.LOTTIE_FLAG_REDUCED_MOTION,
                1f, -1f, 10f, 20f, 45f, 0);
        pb.step(rmOutsideSeg, slotH, 0f, false);
        assertEquals(45f, pb.frame, 1e-4f);

        final LottieProps rmDefault = new LottieProps(
                1, true, NvLottieTables.Values.LottieLoopMode.LOOP,
                NvLottieTables.Values.LottieFit.CONTAIN, NvLottiePolicy.LOTTIE_FLAG_REDUCED_MOTION,
                1f, -1f, 10f, 20f, -1f, 0);
        pb.step(rmDefault, slotH, 0f, false);
        assertEquals(10f, pb.frame, 1e-4f);
    }

    private static int[] buildDiamondWords(int levels, int fanout) {
        final V2TestAssetBuilder b = new V2TestAssetBuilder(100f, 100f, 60f, 0f, 60f);
        final int none = NvLottieFormatPolicy.LOTTIE_NONE_INDEX;
        for (int lvl = 0; lvl < levels; lvl++) {
            final int first = b.layers.size();
            for (int j = 0; j < fanout; j++) {
                b.layers.add(new int[] {
                        NvLottieFormatPolicy.LOTTIE_LAYER_PRECOMP, none,
                        Float.floatToRawIntBits(0f), Float.floatToRawIntBits(60f), Float.floatToRawIntBits(0f),
                        none, none, none, none, none,
                        lvl + 1, 0, 0, 0, Float.floatToRawIntBits(1f),
                        0, NvLottieFormatPolicy.LOTTIE_MATTE_NONE, none
                });
            }
            b.comps.add(new int[] {first, fanout});
        }
        b.comps.add(new int[] {0, 0});
        return b.buildWords();
    }

    @Test
    void precompDiamondDagRejectsExponentialAndAllowsBounded() {
        final int[] bomb = buildDiamondWords(NvLottieFormatPolicy.LOTTIE_MAX_PRECOMP_DEPTH, 128);
        assertFalse(LottiePlayback.parseHeader(bomb, new LottiePlayback.Header()));

        final int[] bounded = buildDiamondWords(4, 4);
        final LottiePlayback.Header h = new LottiePlayback.Header();
        assertTrue(LottiePlayback.parseHeader(bounded, h));
        final LottieEvaluator eval = new LottieEvaluator();
        eval.evaluateFrame(bounded, h, 0f);
    }
}
