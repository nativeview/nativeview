package io.github.nativeview.modules.lottie;

import java.util.Arrays;

import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy;

/** Zero-boxing per-frame evaluator over validated flat {@code NVLT} v2 int words. */
public final class LottieEvaluator {
    public static final byte CMD_FILL = 0;
    public static final byte CMD_STROKE = 1;
    public static final byte CMD_GRAD_FILL = 2;
    public static final byte CMD_GRAD_STROKE = 3;
    public static final byte CMD_BEGIN_MATTE = 4;
    public static final byte CMD_BEGIN_MATTE_MASK = 5;
    public static final byte CMD_END_MATTE = 6;

    private static final int INITIAL_CAP = 64;

    public int cmdCount = 0;
    public byte[] cmdKind = new byte[INITIAL_CAP];
    public int[] cmdStart = new int[INITIAL_CAP];
    public int[] cmdEnd = new int[INITIAL_CAP];
    public int[] cmdArgb = new int[INITIAL_CAP];
    public boolean[] cmdEvenOdd = new boolean[INITIAL_CAP];
    public float[] cmdStrokeWidth = new float[INITIAL_CAP];
    public byte[] cmdCap = new byte[INITIAL_CAP];
    public byte[] cmdJoin = new byte[INITIAL_CAP];
    public float[] cmdMiter = new float[INITIAL_CAP];
    public int[] cmdDashStart = new int[INITIAL_CAP];
    public int[] cmdDashEnd = new int[INITIAL_CAP];
    public float[] cmdDashOffset = new float[INITIAL_CAP];
    public boolean[] cmdGradRadial = new boolean[INITIAL_CAP];
    public float[] cmdGradX0 = new float[INITIAL_CAP];
    public float[] cmdGradY0 = new float[INITIAL_CAP];
    public float[] cmdGradX1 = new float[INITIAL_CAP];
    public float[] cmdGradY1 = new float[INITIAL_CAP];
    public float[] cmdGradFx = new float[INITIAL_CAP];
    public float[] cmdGradFy = new float[INITIAL_CAP];
    public int[] cmdStopStart = new int[INITIAL_CAP];
    public int[] cmdStopEnd = new int[INITIAL_CAP];
    public boolean[] cmdMatteInverted = new boolean[INITIAL_CAP];

    public int gradStopCount = 0;
    public float[] gradStopOffset = new float[64];
    public int[] gradStopArgb = new int[64];

    public int dashCount = 0;
    public float[] dashFloats = new float[32];

    public final LottieGeometry.PathBuf pathCmds = new LottieGeometry.PathBuf();
    private final LottieGeometry.PathBuf geoCmds = new LottieGeometry.PathBuf();
    private final LottieGeometry.PathBuf trimmedCmds = new LottieGeometry.PathBuf();
    private final LottieGeometry.TrimScratch trimScratch = new LottieGeometry.TrimScratch();
    private final TrackEval tracks = new TrackEval();
    private int[] childIndices = new int[64];
    private int childLen = 0;
    private final int[] parentChain = new int[NvLottieFormatPolicy.LOTTIE_MAX_PARENT_DEPTH + 1];
    private final float[] tmpMat = new float[6];
    private float[][] xfStack = new float[64][6];
    private int layerBudget = LottieValidator.MAX_EXPANDED_LAYERS;

    private float[] xfAt(int depth) {
        if (depth >= xfStack.length) {
            final int oldLen = xfStack.length;
            xfStack = Arrays.copyOf(xfStack, Math.max(oldLen * 2, depth + 1));
            for (int i = oldLen; i < xfStack.length; i++) xfStack[i] = new float[6];
        }
        return xfStack[depth];
    }

    private int allocCmd(byte kind, int cs, int ce) {
        if (cmdCount >= cmdStart.length) {
            final int capN = cmdStart.length * 2;
            cmdKind = Arrays.copyOf(cmdKind, capN);
            cmdStart = Arrays.copyOf(cmdStart, capN);
            cmdEnd = Arrays.copyOf(cmdEnd, capN);
            cmdArgb = Arrays.copyOf(cmdArgb, capN);
            cmdEvenOdd = Arrays.copyOf(cmdEvenOdd, capN);
            cmdStrokeWidth = Arrays.copyOf(cmdStrokeWidth, capN);
            cmdCap = Arrays.copyOf(cmdCap, capN);
            cmdJoin = Arrays.copyOf(cmdJoin, capN);
            cmdMiter = Arrays.copyOf(cmdMiter, capN);
            cmdDashStart = Arrays.copyOf(cmdDashStart, capN);
            cmdDashEnd = Arrays.copyOf(cmdDashEnd, capN);
            cmdDashOffset = Arrays.copyOf(cmdDashOffset, capN);
            cmdGradRadial = Arrays.copyOf(cmdGradRadial, capN);
            cmdGradX0 = Arrays.copyOf(cmdGradX0, capN);
            cmdGradY0 = Arrays.copyOf(cmdGradY0, capN);
            cmdGradX1 = Arrays.copyOf(cmdGradX1, capN);
            cmdGradY1 = Arrays.copyOf(cmdGradY1, capN);
            cmdGradFx = Arrays.copyOf(cmdGradFx, capN);
            cmdGradFy = Arrays.copyOf(cmdGradFy, capN);
            cmdStopStart = Arrays.copyOf(cmdStopStart, capN);
            cmdStopEnd = Arrays.copyOf(cmdStopEnd, capN);
            cmdMatteInverted = Arrays.copyOf(cmdMatteInverted, capN);
        }
        final int i = cmdCount++;
        cmdKind[i] = kind;
        cmdStart[i] = cs;
        cmdEnd[i] = ce;
        cmdArgb[i] = 0;
        cmdEvenOdd[i] = false;
        cmdStrokeWidth[i] = 0f;
        cmdCap[i] = 1;
        cmdJoin[i] = 1;
        cmdMiter[i] = 4f;
        cmdDashStart[i] = 0;
        cmdDashEnd[i] = 0;
        cmdDashOffset[i] = 0f;
        cmdGradRadial[i] = false;
        cmdStopStart[i] = 0;
        cmdStopEnd[i] = 0;
        cmdMatteInverted[i] = false;
        return i;
    }

    void pushGradStop(float offset, float r, float g, float b, float a, float opMul) {
        if (gradStopCount >= gradStopOffset.length) {
            final int cap = gradStopOffset.length * 2;
            gradStopOffset = Arrays.copyOf(gradStopOffset, cap);
            gradStopArgb = Arrays.copyOf(gradStopArgb, cap);
        }
        final int i = gradStopCount++;
        gradStopOffset[i] = LottiePlayback.clamp(offset, 0f, 1f);
        final int rr = TrackEval.clampByte(LottiePlayback.clamp(r, 0f, 1f) * 255f);
        final int gg = TrackEval.clampByte(LottiePlayback.clamp(g, 0f, 1f) * 255f);
        final int bb = TrackEval.clampByte(LottiePlayback.clamp(b, 0f, 1f) * 255f);
        final int aa = TrackEval.clampByte(LottiePlayback.clamp(a, 0f, 1f) * opMul * 255f);
        gradStopArgb[i] = (aa << 24) | (rr << 16) | (gg << 8) | bb;
    }

    void pushDash(float v) {
        if (dashCount >= dashFloats.length) {
            dashFloats = Arrays.copyOf(dashFloats, dashFloats.length * 2);
        }
        dashFloats[dashCount++] = v;
    }

    private void pushChildIndex(int idx) {
        if (childLen >= childIndices.length) {
            childIndices = Arrays.copyOf(childIndices, childIndices.length * 2);
        }
        childIndices[childLen++] = idx;
    }

    public void evaluateFrame(int[] words, LottiePlayback.Header h, float frame) {
        evaluateFrame(words, h, frame, null, false, 0, false);
    }

    public void evaluateFrame(
            int[] words,
            LottiePlayback.Header h,
            float frame,
            int[] slotWords,
            boolean hasPrimaryColor,
            int primaryColorRgba,
            boolean mirrorX) {
        cmdCount = 0;
        gradStopCount = 0;
        dashCount = 0;
        pathCmds.clear();
        geoCmds.clear();
        childLen = 0;
        layerBudget = LottieValidator.MAX_EXPANDED_LAYERS;
        tracks.beginFrame(slotWords, hasPrimaryColor, primaryColorRgba);

        final float safeF = Float.isFinite(frame) ? frame : 0f;
        final float[] rootXf = xfAt(0);
        if (mirrorX) {
            rootXf[0] = -1f; rootXf[1] = 0f;
            rootXf[2] = 0f;  rootXf[3] = 1f;
            rootXf[4] = h.width; rootXf[5] = 0f;
        } else {
            rootXf[0] = 1f; rootXf[1] = 0f;
            rootXf[2] = 0f; rootXf[3] = 1f;
            rootXf[4] = 0f; rootXf[5] = 0f;
        }
        evalComp(words, h, 0, safeF, rootXf, 1f, 0, 0, 1);
        tracks.endFrame();
    }

    private float resolveLayerXf(int[] w, LottiePlayback.Header h, int li, float frame, float[] parentXf, float parentOp, float[] outXf) {
        int len = 0, cur = li;
        while (cur >= 0 && cur < h.layerCount && len <= NvLottieFormatPolicy.LOTTIE_MAX_PARENT_DEPTH) {
            parentChain[len++] = cur;
            final int p = w[h.offLayers + cur * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS + 1];
            if (p == NvLottieFormatPolicy.LOTTIE_NONE_INDEX) break;
            cur = p;
        }
        System.arraycopy(parentXf, 0, outXf, 0, 6);
        final float[] tt = tracks.tmpTrack;
        for (int i = len - 1; i >= 0; i--) {
            final int lb = h.offLayers + parentChain[i] * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
            tracks.evalTrack(w, h, w[lb + 5], frame, 0f, 0f, 0f, 0f, true);
            final float ax = tt[0], ay = tt[1];
            tracks.evalTrack(w, h, w[lb + 6], frame, 0f, 0f, 0f, 0f, true);
            final float px = tt[0], py = tt[1];
            tracks.evalTrack(w, h, w[lb + 7], frame, 100f, 100f, 0f, 0f, true);
            final float sx = tt[0], sy = tt[1];
            final float rot = tracks.eval1d(w, h, w[lb + 8], frame, 0f);
            LottieGeometry.buildLottieMatrix(ax, ay, px, py, sx, sy, rot, tmpMat);
            LottieGeometry.mulMatrix(outXf, tmpMat, outXf);
        }
        final int lb = h.offLayers + li * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
        final float ownOp = LottiePlayback.clamp(tracks.eval1d(w, h, w[lb + 9], frame, 100f) * 0.01f, 0f, 1f);
        return parentOp * ownOp;
    }

    private void evalComp(
            int[] w, LottiePlayback.Header h, int compIdx, float frame,
            float[] parentXf, float parentOp, int precompDepth, int matteDepth, int xfDepth) {
        if (precompDepth > NvLottieFormatPolicy.LOTTIE_MAX_PRECOMP_DEPTH || compIdx < 0 || compIdx >= h.compCount || layerBudget <= 0) return;
        final int cb = h.offComps + compIdx * NvLottieFormatPolicy.LOTTIE_COMP_WORDS;
        final int firstL = w[cb], cntL = w[cb + 1];
        final int skipMask = NvLottieFormatPolicy.LOTTIE_LAYER_FLAG_HIDDEN | NvLottieFormatPolicy.LOTTIE_LAYER_FLAG_MATTE_SOURCE;
        for (int rev = cntL - 1; rev >= 0 && layerBudget > 0; rev--) {
            final int li = firstL + rev;
            if (li < 0 || li >= h.layerCount) continue;
            final int lb = h.offLayers + li * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
            if ((w[lb + 15] & skipMask) != 0) continue;
            evalLayerWithMatte(w, h, li, frame, parentXf, parentOp, precompDepth, matteDepth, xfDepth);
        }
    }

    private void evalLayerWithMatte(
            int[] w, LottiePlayback.Header h, int li, float frame,
            float[] parentXf, float parentOp, int precompDepth, int matteDepth, int xfDepth) {
        if (layerBudget <= 0) return;
        layerBudget--;
        final int lb = h.offLayers + li * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
        final int matteMode = w[lb + 16];
        final int matteIdx = w[lb + 17];
        final boolean hasMatte = matteMode != NvLottieFormatPolicy.LOTTIE_MATTE_NONE
                && matteIdx != NvLottieFormatPolicy.LOTTIE_NONE_INDEX
                && matteIdx >= 0
                && matteIdx < h.layerCount
                && matteDepth < NvLottieFormatPolicy.LOTTIE_MAX_MATTE_DEPTH;
        if (!hasMatte) {
            evalLayerBody(w, h, li, frame, parentXf, parentOp, precompDepth, matteDepth, xfDepth);
            return;
        }

        final int beginIdx = cmdCount;
        allocCmd(CMD_BEGIN_MATTE, 0, 0);
        final int contentStart = cmdCount;

        evalLayerBody(w, h, li, frame, parentXf, parentOp, precompDepth, matteDepth, xfDepth);
        if (cmdCount == contentStart) {
            cmdCount = beginIdx;
            return;
        }

        final boolean inverted = matteMode == NvLottieFormatPolicy.LOTTIE_MATTE_ALPHA_INVERTED
                || matteMode == NvLottieFormatPolicy.LOTTIE_MATTE_LUMA_INVERTED;
        final int maskIdx = allocCmd(CMD_BEGIN_MATTE_MASK, 0, 0);
        cmdMatteInverted[maskIdx] = inverted;

        final int mlb = h.offLayers + matteIdx * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
        if ((w[mlb + 15] & NvLottieFormatPolicy.LOTTIE_LAYER_FLAG_HIDDEN) == 0) {
            evalLayerWithMatte(w, h, matteIdx, frame, parentXf, 1f, precompDepth, matteDepth + 1, xfDepth);
        }
        allocCmd(CMD_END_MATTE, 0, 0);
    }

    private void evalLayerBody(
            int[] w, LottiePlayback.Header h, int li, float frame,
            float[] parentXf, float parentOp, int precompDepth, int matteDepth, int xfDepth) {
        final int lb = h.offLayers + li * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
        final float ip = Float.intBitsToFloat(w[lb + 2]), op = Float.intBitsToFloat(w[lb + 3]);
        if (frame < ip || frame >= op) {
            if (!(frame == op && Math.abs(op - ip) > 1e-4f && frame == h.outFrame)) return;
        }
        final float[] layerXf = xfAt(xfDepth);
        final float layerOp = resolveLayerXf(w, h, li, frame, parentXf, parentOp, layerXf);
        if (layerOp <= 1e-4f) return;

        final int kind = w[lb];
        if (kind == NvLottieFormatPolicy.LOTTIE_LAYER_SOLID) {
            final float sw = Float.intBitsToFloat(w[lb + 12]), sh = Float.intBitsToFloat(w[lb + 13]);
            if (sw > 0f && sh > 0f) {
                final int raw = w[lb + 11];
                final int r = raw & 0xFF, g = (raw >>> 8) & 0xFF, b = (raw >>> 16) & 0xFF;
                final int a = TrackEval.clampByte(((raw >>> 24) & 0xFF) * layerOp);
                if (a > 0) {
                    final int cs = pathCmds.count;
                    LottieGeometry.emitRect(sw * 0.5f, sh * 0.5f, sw, sh, 0f, false, layerXf, pathCmds);
                    if (pathCmds.count > cs) {
                        final int ci = allocCmd(CMD_FILL, cs, pathCmds.count);
                        cmdArgb[ci] = (a << 24) | (r << 16) | (g << 8) | b;
                    }
                }
            }
        } else if (kind == NvLottieFormatPolicy.LOTTIE_LAYER_SHAPE) {
            final int firstS = w[lb + 10], cntS = w[lb + 11];
            final int geoBase = geoCmds.count;
            evalShapeScope(w, h, firstS, firstS + cntS, frame, layerXf, layerOp, false, 0f, 100f, 0f, false, 0, xfDepth + 1);
            geoCmds.truncate(geoBase);
        } else if (kind == NvLottieFormatPolicy.LOTTIE_LAYER_PRECOMP) {
            final int childComp = w[lb + 10];
            final float st = Float.intBitsToFloat(w[lb + 4]);
            final float sr = Float.intBitsToFloat(w[lb + 14]);
            if (sr != 0f) {
                evalComp(w, h, childComp, (frame - st) / sr, layerXf, layerOp, precompDepth + 1, matteDepth, xfDepth + 1);
            }
        }
    }

    private void evalShapeScope(
            int[] w, LottiePlayback.Header h, int startSi, int endSi, float frame,
            float[] xf, float opacity, boolean hasTrim, float trimS, float trimE, float trimO, boolean trimInd,
            int depth, int xfDepth) {
        if (depth > NvLottieFormatPolicy.LOTTIE_MAX_GROUP_DEPTH || startSi >= endSi || endSi > h.shapeCount) return;
        final int listBase = childLen;
        int si = startSi;
        while (si < endSi) {
            final int sb = h.offShapes + si * NvLottieFormatPolicy.LOTTIE_SHAPE_WORDS;
            final int kind = w[sb];
            final boolean hidden = (w[sb + 11] & 1) != 0;
            if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_GROUP_START) {
                final int childCount = w[sb + 8];
                if (childCount < 0 || si + 1L + childCount >= endSi) break;
                pushChildIndex(si);
                si += 1 + childCount + 1;
            } else {
                pushChildIndex(si);
                if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_TRIM && !hidden) {
                    hasTrim = true;
                    trimS = tracks.eval1d(w, h, w[sb + 1], frame, 0f);
                    trimE = tracks.eval1d(w, h, w[sb + 2], frame, 100f);
                    trimO = tracks.eval1d(w, h, w[sb + 3], frame, 0f);
                    trimInd = (w[sb + 10] == 2);
                }
                si++;
            }
        }
        final int listEnd = childLen;
        final int geoStart = geoCmds.count;
        final float[] tt = tracks.tmpTrack;

        for (int pos = listBase; pos < listEnd; pos++) {
            final int idx = childIndices[pos];
            final int sb = h.offShapes + idx * NvLottieFormatPolicy.LOTTIE_SHAPE_WORDS;
            if ((w[sb + 11] & 1) != 0) continue;
            final int kind = w[sb];
            if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_PATH) {
                tracks.emitPathKfs(geoCmds, w, h, w[sb + 8], w[sb + 9], frame, xf);
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_RECT) {
                tracks.evalTrack(w, h, w[sb + 1], frame, 0f, 0f, 0f, 0f, true);
                final float px = tt[0], py = tt[1];
                tracks.evalTrack(w, h, w[sb + 2], frame, 0f, 0f, 0f, 0f, true);
                final float sx = tt[0], sy = tt[1];
                final float r = tracks.eval1d(w, h, w[sb + 3], frame, 0f);
                LottieGeometry.emitRect(px, py, sx, sy, r, w[sb + 10] == 3, xf, geoCmds);
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_ELLIPSE) {
                tracks.evalTrack(w, h, w[sb + 1], frame, 0f, 0f, 0f, 0f, true);
                final float px = tt[0], py = tt[1];
                tracks.evalTrack(w, h, w[sb + 2], frame, 0f, 0f, 0f, 0f, true);
                final boolean ccw = (w[sb + 10] == 3);
                LottieGeometry.emitEllipse(px, py, tt[0], tt[1], ccw, xf, geoCmds);
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_POLYSTAR) {
                tracks.evalTrack(w, h, w[sb + 1], frame, 0f, 0f, 0f, 0f, true);
                final float px = tt[0], py = tt[1];
                LottieGeometry.emitPolystar(w[sb + 10] != 2, px, py,
                        tracks.eval1d(w, h, w[sb + 2], frame, 5f),
                        tracks.eval1d(w, h, w[sb + 3], frame, 0f),
                        tracks.eval1d(w, h, w[sb + 4], frame, 25f),
                        tracks.eval1d(w, h, w[sb + 5], frame, 50f),
                        tracks.eval1d(w, h, w[sb + 6], frame, 0f),
                        tracks.eval1d(w, h, w[sb + 7], frame, 0f), xf, geoCmds);
            }
        }
        final int geoEnd = geoCmds.count;

        for (int pos = listEnd - 1; pos >= listBase; pos--) {
            final int idx = childIndices[pos];
            final int sb = h.offShapes + idx * NvLottieFormatPolicy.LOTTIE_SHAPE_WORDS;
            if ((w[sb + 11] & 1) != 0) continue;
            final int kind = w[sb];
            if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_GROUP_START) {
                tracks.evalTrack(w, h, w[sb + 1], frame, 0f, 0f, 0f, 0f, true);
                final float ax = tt[0], ay = tt[1];
                tracks.evalTrack(w, h, w[sb + 2], frame, 0f, 0f, 0f, 0f, true);
                final float px = tt[0], py = tt[1];
                tracks.evalTrack(w, h, w[sb + 3], frame, 100f, 100f, 0f, 0f, true);
                final float sx = tt[0], sy = tt[1];
                final float rot = tracks.eval1d(w, h, w[sb + 4], frame, 0f);
                final float gop = LottiePlayback.clamp(tracks.eval1d(w, h, w[sb + 5], frame, 100f) * 0.01f, 0f, 1f);
                final float childOp = opacity * gop;
                final int childCount = w[sb + 8];
                if (childCount >= 0 && idx + 1L + childCount < endSi && childOp > 1e-4f) {
                    final float[] childXf = xfAt(xfDepth);
                    LottieGeometry.buildLottieMatrix(ax, ay, px, py, sx, sy, rot, tmpMat);
                    LottieGeometry.mulMatrix(xf, tmpMat, childXf);
                    evalShapeScope(w, h, idx + 1, idx + 1 + childCount, frame, childXf, childOp,
                            hasTrim, trimS, trimE, trimO, trimInd, depth + 1, xfDepth + 1);
                }
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_FILL && geoEnd > geoStart) {
                tracks.evalColor(w, h, w[sb + 1], frame);
                final int r = TrackEval.clampByte(LottiePlayback.clamp(tt[0], 0f, 1f) * 255f);
                final int g = TrackEval.clampByte(LottiePlayback.clamp(tt[1], 0f, 1f) * 255f);
                final int b = TrackEval.clampByte(LottiePlayback.clamp(tt[2], 0f, 1f) * 255f);
                final float ca = LottiePlayback.clamp(tt[3], 0f, 1f);
                final float fo = LottiePlayback.clamp(tracks.eval1d(w, h, w[sb + 2], frame, 100f) * 0.01f, 0f, 1f);
                final int a = TrackEval.clampByte(opacity * fo * ca * 255f);
                if (a > 0) {
                    final int ci = emitPathCmd(CMD_FILL, geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd);
                    if (ci >= 0) {
                        cmdArgb[ci] = (a << 24) | (r << 16) | (g << 8) | b;
                        cmdEvenOdd[ci] = (w[sb + 10] == 2);
                    }
                }
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_STROKE && geoEnd > geoStart) {
                tracks.evalColor(w, h, w[sb + 1], frame);
                final int r = TrackEval.clampByte(LottiePlayback.clamp(tt[0], 0f, 1f) * 255f);
                final int g = TrackEval.clampByte(LottiePlayback.clamp(tt[1], 0f, 1f) * 255f);
                final int b = TrackEval.clampByte(LottiePlayback.clamp(tt[2], 0f, 1f) * 255f);
                final float ca = LottiePlayback.clamp(tt[3], 0f, 1f);
                final float so = LottiePlayback.clamp(tracks.eval1d(w, h, w[sb + 2], frame, 100f) * 0.01f, 0f, 1f);
                final float scale = LottieGeometry.approxScale(xf);
                final float sw = Math.max(tracks.eval1d(w, h, w[sb + 3], frame, 1f), 0f) * scale;
                final int a = TrackEval.clampByte(opacity * so * ca * 255f);
                if (a > 0 && sw > 1e-4f) {
                    tracks.evalDashes(this, w, h, w[sb + 8], w[sb + 9], w[sb + 4], frame, scale);
                    final int ci = emitPathCmd(CMD_STROKE, geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd);
                    if (ci >= 0) {
                        cmdArgb[ci] = (a << 24) | (r << 16) | (g << 8) | b;
                        fillStrokeFields(ci, sw, w[sb + 10]);
                    }
                }
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_GRADIENT_FILL && geoEnd > geoStart) {
                final float go = LottiePlayback.clamp(tracks.eval1d(w, h, w[sb + 3], frame, 100f) * 0.01f, 0f, 1f);
                final float effOp = opacity * go;
                if (effOp > 1e-4f) {
                    final int gType = w[sb + 9];
                    final boolean radial = (gType == NvLottieFormatPolicy.LOTTIE_GRADIENT_RADIAL);
                    tracks.evalGradientGeometry(w, h, radial, w[sb + 1], w[sb + 2], w[sb + 4], w[sb + 5], frame, xf);
                    final int stopStart = tracks.evalGradientStops(this, w, h, w[sb + 8], frame, effOp);
                    if (gradStopCount > stopStart) {
                        final int ci = emitPathCmd(CMD_GRAD_FILL, geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd);
                        if (ci >= 0) {
                            cmdEvenOdd[ci] = (w[sb + 10] == 2);
                            fillGradFields(ci, radial, stopStart, gradStopCount);
                        }
                    }
                }
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_GRADIENT_STROKE && geoEnd > geoStart) {
                final float go = LottiePlayback.clamp(tracks.eval1d(w, h, w[sb + 3], frame, 100f) * 0.01f, 0f, 1f);
                final float scale = LottieGeometry.approxScale(xf);
                final float sw = Math.max(tracks.eval1d(w, h, w[sb + 4], frame, 1f), 0f) * scale;
                final float effOp = opacity * go;
                if (effOp > 1e-4f && sw > 1e-4f) {
                    final int flags = w[sb + 11];
                    final boolean radial = (flags & 2) != 0;
                    tracks.evalGradientGeometry(w, h, radial, w[sb + 1], w[sb + 2], w[sb + 6], w[sb + 7], frame, xf);
                    final int stopStart = tracks.evalGradientStops(this, w, h, w[sb + 8], frame, effOp);
                    if (gradStopCount > stopStart) {
                        tracks.evalDashes(this, w, h, w[sb + 9], (flags >>> 8) & 0xFF, w[sb + 5], frame, scale);
                        final int ci = emitPathCmd(CMD_GRAD_STROKE, geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd);
                        if (ci >= 0) {
                            fillGradFields(ci, radial, stopStart, gradStopCount);
                            fillStrokeFields(ci, sw, w[sb + 10]);
                        }
                    }
                }
            }
        }
        childLen = listBase;
        geoCmds.truncate(geoStart);
    }

    private void fillGradFields(int ci, boolean radial, int stopStart, int stopEnd) {
        final float[] gg = tracks.tmpGradGeom;
        cmdGradRadial[ci] = radial;
        cmdGradX0[ci] = gg[0];
        cmdGradY0[ci] = gg[1];
        cmdGradX1[ci] = gg[2];
        cmdGradY1[ci] = gg[3];
        cmdGradFx[ci] = gg[4];
        cmdGradFy[ci] = gg[5];
        cmdStopStart[ci] = stopStart;
        cmdStopEnd[ci] = stopEnd;
    }

    private void fillStrokeFields(int ci, float sw, int aux2) {
        cmdStrokeWidth[ci] = sw;
        cmdCap[ci] = (byte) (aux2 & 0xF);
        cmdJoin[ci] = (byte) ((aux2 >>> 4) & 0xF);
        cmdMiter[ci] = Math.max((aux2 >>> 8) * 0.1f, 1f);
        cmdDashStart[ci] = tracks.tmpDashRange[0];
        cmdDashEnd[ci] = tracks.tmpDashRange[1];
        cmdDashOffset[ci] = tracks.tmpDashOffset;
    }

    private int emitPathCmd(byte kind, int gs, int ge, boolean hasTrim, float ts, float te, float to, boolean ind) {
        final int cs = pathCmds.count;
        if (hasTrim) {
            trimScratch.apply(geoCmds, gs, ge, ts, te, to, ind, trimmedCmds);
            pathCmds.appendSlice(trimmedCmds, 0, trimmedCmds.count);
        } else {
            pathCmds.appendSlice(geoCmds, gs, ge);
        }
        return pathCmds.count > cs ? allocCmd(kind, cs, pathCmds.count) : -1;
    }
}
