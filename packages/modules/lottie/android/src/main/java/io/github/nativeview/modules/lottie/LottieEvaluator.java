package io.github.nativeview.modules.lottie;

import java.util.Arrays;

import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy;

/** Zero-boxing per-frame evaluator over validated flat {@code nv.res.lottie} int words. */
public final class LottieEvaluator {
    public int cmdCount = 0;
    public int[] cmdStart = new int[64];
    public int[] cmdEnd = new int[64];
    public boolean[] cmdIsStroke = new boolean[64];
    public int[] cmdArgb = new int[64];
    public boolean[] cmdEvenOdd = new boolean[64];
    public float[] cmdStrokeWidth = new float[64];
    public byte[] cmdCap = new byte[64];
    public byte[] cmdJoin = new byte[64];
    public float[] cmdMiter = new float[64];

    public final LottieGeometry.PathBuf pathCmds = new LottieGeometry.PathBuf();
    private final LottieGeometry.PathBuf geoCmds = new LottieGeometry.PathBuf();
    private final LottieGeometry.PathBuf trimmedCmds = new LottieGeometry.PathBuf();
    private final LottieGeometry.TrimScratch trimScratch = new LottieGeometry.TrimScratch();
    private int[] childIndices = new int[64];
    private int childLen = 0;
    private final int[] parentChain = new int[NvLottieFormatPolicy.LOTTIE_MAX_PARENT_DEPTH + 1];
    private final float[] tmpTrack = new float[4];
    private final float[] tmpMat = new float[6];
    private final float[] tmpV0 = new float[6];
    private final float[] tmpV1 = new float[6];
    private final float[] tmpVf = new float[6];

    private void pushCmd(int cs, int ce, boolean isStroke, int argb, boolean evenOdd, float sw, byte cap, byte join, float miter) {
        if (cmdCount >= cmdStart.length) {
            final int capN = cmdStart.length * 2;
            cmdStart = Arrays.copyOf(cmdStart, capN);
            cmdEnd = Arrays.copyOf(cmdEnd, capN);
            cmdIsStroke = Arrays.copyOf(cmdIsStroke, capN);
            cmdArgb = Arrays.copyOf(cmdArgb, capN);
            cmdEvenOdd = Arrays.copyOf(cmdEvenOdd, capN);
            cmdStrokeWidth = Arrays.copyOf(cmdStrokeWidth, capN);
            cmdCap = Arrays.copyOf(cmdCap, capN);
            cmdJoin = Arrays.copyOf(cmdJoin, capN);
            cmdMiter = Arrays.copyOf(cmdMiter, capN);
        }
        final int i = cmdCount++;
        cmdStart[i] = cs;
        cmdEnd[i] = ce;
        cmdIsStroke[i] = isStroke;
        cmdArgb[i] = argb;
        cmdEvenOdd[i] = evenOdd;
        cmdStrokeWidth[i] = sw;
        cmdCap[i] = cap;
        cmdJoin[i] = join;
        cmdMiter[i] = miter;
    }

    private void pushChildIndex(int idx) {
        if (childLen >= childIndices.length) {
            childIndices = Arrays.copyOf(childIndices, childIndices.length * 2);
        }
        childIndices[childLen++] = idx;
    }

    public void evaluateFrame(int[] words, LottiePlayback.Header h, float frame) {
        cmdCount = 0;
        pathCmds.clear();
        geoCmds.clear();
        childLen = 0;
        final float safeF = Float.isFinite(frame) ? frame : 0f;
        final float[] ident = new float[] {1f, 0f, 0f, 1f, 0f, 0f};
        evalComp(words, h, 0, safeF, ident, 1f, 0);
    }

    private void evalTrack(int[] w, LottiePlayback.Header h, int tid, float frame, float d0, float d1, float d2) {
        tmpTrack[0] = d0; tmpTrack[1] = d1; tmpTrack[2] = d2; tmpTrack[3] = 0f;
        if (tid == NvLottieFormatPolicy.LOTTIE_NONE_INDEX || tid < 0 || tid >= h.trackCount) return;
        final int tb = h.offTracks + tid * NvLottieFormatPolicy.LOTTIE_TRACK_WORDS;
        final int dims = Math.min(w[tb], 4);
        final int first = w[tb + 1];
        final int kfc = w[tb + 2];
        if (kfc == 0) {
            for (int i = 0; i < dims; i++) tmpTrack[i] = Float.intBitsToFloat(w[h.offFloats + first + i]);
            return;
        }
        final int fkb = h.offKeyframes + first * NvLottieFormatPolicy.LOTTIE_KEYFRAME_WORDS;
        if (frame <= Float.intBitsToFloat(w[fkb]) || kfc == 1) {
            final int vo = w[fkb + 1];
            for (int i = 0; i < dims; i++) tmpTrack[i] = Float.intBitsToFloat(w[h.offFloats + vo + i]);
            return;
        }
        final int lkb = h.offKeyframes + (first + kfc - 1) * NvLottieFormatPolicy.LOTTIE_KEYFRAME_WORDS;
        if (frame >= Float.intBitsToFloat(w[lkb])) {
            final int vo = w[lkb + 1];
            for (int i = 0; i < dims; i++) tmpTrack[i] = Float.intBitsToFloat(w[h.offFloats + vo + i]);
            return;
        }
        int lo = 0, hi = kfc - 1;
        while (lo + 1 < hi) {
            final int mid = (lo + hi) >>> 1;
            if (Float.intBitsToFloat(w[h.offKeyframes + (first + mid) * NvLottieFormatPolicy.LOTTIE_KEYFRAME_WORDS]) <= frame) lo = mid;
            else hi = mid;
        }
        final int k0 = h.offKeyframes + (first + lo) * NvLottieFormatPolicy.LOTTIE_KEYFRAME_WORDS;
        final int k1 = h.offKeyframes + (first + lo + 1) * NvLottieFormatPolicy.LOTTIE_KEYFRAME_WORDS;
        final float ta = Float.intBitsToFloat(w[k0]), tbT = Float.intBitsToFloat(w[k1]);
        final int vo0 = w[k0 + 1], vo1 = w[k1 + 1];
        if ((w[k0 + 6] & 1) != 0 || Math.abs(tbT - ta) <= 1e-6f) {
            for (int i = 0; i < dims; i++) tmpTrack[i] = Float.intBitsToFloat(w[h.offFloats + vo0 + i]);
            return;
        }
        final float u = LottiePlayback.clamp((frame - ta) / (tbT - ta), 0f, 1f);
        final float e = LottieGeometry.solveEasing(u,
                Float.intBitsToFloat(w[k0 + 2]), Float.intBitsToFloat(w[k0 + 3]),
                Float.intBitsToFloat(w[k0 + 4]), Float.intBitsToFloat(w[k0 + 5]));
        for (int i = 0; i < dims; i++) {
            final float a = Float.intBitsToFloat(w[h.offFloats + vo0 + i]);
            final float b = Float.intBitsToFloat(w[h.offFloats + vo1 + i]);
            tmpTrack[i] = a + (b - a) * e;
        }
    }

    private float eval1d(int[] w, LottiePlayback.Header h, int tid, float frame, float def) {
        evalTrack(w, h, tid, frame, def, 0f, 0f);
        return tmpTrack[0];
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
        for (int i = len - 1; i >= 0; i--) {
            final int lb = h.offLayers + parentChain[i] * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
            evalTrack(w, h, w[lb + 5], frame, 0f, 0f, 0f);
            final float ax = tmpTrack[0], ay = tmpTrack[1];
            evalTrack(w, h, w[lb + 6], frame, 0f, 0f, 0f);
            final float px = tmpTrack[0], py = tmpTrack[1];
            evalTrack(w, h, w[lb + 7], frame, 100f, 100f, 0f);
            final float sx = tmpTrack[0], sy = tmpTrack[1];
            final float rot = eval1d(w, h, w[lb + 8], frame, 0f);
            LottieGeometry.buildLottieMatrix(ax, ay, px, py, sx, sy, rot, tmpMat);
            LottieGeometry.mulMatrix(outXf, tmpMat, outXf);
        }
        final int lb = h.offLayers + li * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
        final float ownOp = LottiePlayback.clamp(eval1d(w, h, w[lb + 9], frame, 100f) * 0.01f, 0f, 1f);
        return parentOp * ownOp;
    }

    private void evalComp(int[] w, LottiePlayback.Header h, int compIdx, float frame, float[] parentXf, float parentOp, int depth) {
        if (depth > NvLottieFormatPolicy.LOTTIE_MAX_PRECOMP_DEPTH || compIdx < 0 || compIdx >= h.compCount) return;
        final int cb = h.offComps + compIdx * NvLottieFormatPolicy.LOTTIE_COMP_WORDS;
        final int firstL = w[cb], cntL = w[cb + 1];
        final float[] layerXf = new float[6];

        for (int rev = cntL - 1; rev >= 0; rev--) {
            final int li = firstL + rev;
            if (li < 0 || li >= h.layerCount) continue;
            final int lb = h.offLayers + li * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
            if ((w[lb + 15] & 1) != 0) continue;
            final float ip = Float.intBitsToFloat(w[lb + 2]), op = Float.intBitsToFloat(w[lb + 3]);
            if (frame < ip || frame >= op) {
                if (!(frame == op && Math.abs(op - ip) > 1e-4f && frame == h.outFrame)) continue;
            }
            final float layerOp = resolveLayerXf(w, h, li, frame, parentXf, parentOp, layerXf);
            if (layerOp <= 1e-4f) continue;

            final int kind = w[lb];
            if (kind == NvLottieFormatPolicy.LOTTIE_LAYER_NULL) {
                continue;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_LAYER_SOLID) {
                final float sw = Float.intBitsToFloat(w[lb + 12]), sh = Float.intBitsToFloat(w[lb + 13]);
                if (sw > 0f && sh > 0f) {
                    final int raw = w[lb + 11];
                    final int r = raw & 0xFF, g = (raw >>> 8) & 0xFF, b = (raw >>> 16) & 0xFF;
                    final int a = Math.max(0, Math.min(255, Math.round(((raw >>> 24) & 0xFF) * layerOp)));
                    if (a > 0) {
                        final int cs = pathCmds.count;
                        LottieGeometry.emitRect(sw * 0.5f, sh * 0.5f, sw, sh, 0f, false, layerXf, pathCmds);
                        if (pathCmds.count > cs) {
                            pushCmd(cs, pathCmds.count, false, (a << 24) | (r << 16) | (g << 8) | b, false, 0f, (byte) 1, (byte) 1, 4f);
                        }
                    }
                }
            } else if (kind == NvLottieFormatPolicy.LOTTIE_LAYER_SHAPE) {
                final int firstS = w[lb + 10], cntS = w[lb + 11];
                final int geoBase = geoCmds.count;
                evalShapeScope(w, h, firstS, firstS + cntS, frame, layerXf, layerOp, false, 0f, 100f, 0f, false, 0);
                geoCmds.truncate(geoBase);
            } else if (kind == NvLottieFormatPolicy.LOTTIE_LAYER_PRECOMP) {
                final int childComp = w[lb + 10];
                final float st = Float.intBitsToFloat(w[lb + 4]);
                final float sr = Float.intBitsToFloat(w[lb + 14]);
                if (sr != 0f) evalComp(w, h, childComp, (frame - st) / sr, layerXf, layerOp, depth + 1);
            }
        }
    }

    private void evalShapeScope(
            int[] w, LottiePlayback.Header h, int startSi, int endSi, float frame,
            float[] xf, float opacity, boolean hasTrim, float trimS, float trimE, float trimO, boolean trimInd, int depth) {
        if (depth > NvLottieFormatPolicy.LOTTIE_MAX_GROUP_DEPTH || startSi >= endSi || endSi > h.shapeCount) return;
        final int listBase = childLen;
        int si = startSi;
        while (si < endSi) {
            final int sb = h.offShapes + si * NvLottieFormatPolicy.LOTTIE_SHAPE_WORDS;
            final int kind = w[sb];
            final boolean hidden = (w[sb + 11] & 1) != 0;
            pushChildIndex(si);
            if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_GROUP_START) {
                si += 1 + w[sb + 8] + 1;
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_GROUP_END) {
                si++;
            } else {
                if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_TRIM && !hidden) {
                    hasTrim = true;
                    trimS = eval1d(w, h, w[sb + 1], frame, 0f);
                    trimE = eval1d(w, h, w[sb + 2], frame, 100f);
                    trimO = eval1d(w, h, w[sb + 3], frame, 0f);
                    trimInd = (w[sb + 10] == 2);
                }
                si++;
            }
        }
        final int listEnd = childLen;
        final int geoStart = geoCmds.count;

        for (int pos = listBase; pos < listEnd; pos++) {
            final int idx = childIndices[pos];
            final int sb = h.offShapes + idx * NvLottieFormatPolicy.LOTTIE_SHAPE_WORDS;
            if ((w[sb + 11] & 1) != 0) continue;
            final int kind = w[sb];
            if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_PATH) {
                emitPathKfs(w, h, w[sb + 8], w[sb + 9], frame, xf);
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_RECT) {
                evalTrack(w, h, w[sb + 1], frame, 0f, 0f, 0f);
                final float px = tmpTrack[0], py = tmpTrack[1];
                evalTrack(w, h, w[sb + 2], frame, 0f, 0f, 0f);
                final float sx = tmpTrack[0], sy = tmpTrack[1];
                final float r = eval1d(w, h, w[sb + 3], frame, 0f);
                LottieGeometry.emitRect(px, py, sx, sy, r, w[sb + 10] == 3, xf, geoCmds);
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_ELLIPSE) {
                evalTrack(w, h, w[sb + 1], frame, 0f, 0f, 0f);
                final float px = tmpTrack[0], py = tmpTrack[1];
                evalTrack(w, h, w[sb + 2], frame, 0f, 0f, 0f);
                final boolean ccw = w[sb + 10] == 3;
                LottieGeometry.emitEllipse(px, py, tmpTrack[0], tmpTrack[1], ccw, xf, geoCmds);
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_POLYSTAR) {
                evalTrack(w, h, w[sb + 1], frame, 0f, 0f, 0f);
                final float px = tmpTrack[0], py = tmpTrack[1];
                LottieGeometry.emitPolystar(w[sb + 10] != 2, px, py,
                        eval1d(w, h, w[sb + 2], frame, 5f),
                        eval1d(w, h, w[sb + 3], frame, 0f),
                        eval1d(w, h, w[sb + 4], frame, 25f),
                        eval1d(w, h, w[sb + 5], frame, 50f),
                        eval1d(w, h, w[sb + 6], frame, 0f),
                        eval1d(w, h, w[sb + 7], frame, 0f), xf, geoCmds);
            }
        }
        final int geoEnd = geoCmds.count;

        for (int pos = listEnd - 1; pos >= listBase; pos--) {
            final int idx = childIndices[pos];
            final int sb = h.offShapes + idx * NvLottieFormatPolicy.LOTTIE_SHAPE_WORDS;
            if ((w[sb + 11] & 1) != 0) continue;
            final int kind = w[sb];
            if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_GROUP_START) {
                evalTrack(w, h, w[sb + 1], frame, 0f, 0f, 0f);
                final float ax = tmpTrack[0], ay = tmpTrack[1];
                evalTrack(w, h, w[sb + 2], frame, 0f, 0f, 0f);
                final float px = tmpTrack[0], py = tmpTrack[1];
                evalTrack(w, h, w[sb + 3], frame, 100f, 100f, 0f);
                final float sx = tmpTrack[0], sy = tmpTrack[1];
                final float rot = eval1d(w, h, w[sb + 4], frame, 0f);
                final float gop = LottiePlayback.clamp(eval1d(w, h, w[sb + 5], frame, 100f) * 0.01f, 0f, 1f);
                final float childOp = opacity * gop;
                if (childOp > 1e-4f) {
                    final float[] childXf = new float[6];
                    LottieGeometry.buildLottieMatrix(ax, ay, px, py, sx, sy, rot, tmpMat);
                    LottieGeometry.mulMatrix(xf, tmpMat, childXf);
                    evalShapeScope(w, h, idx + 1, idx + 1 + w[sb + 8], frame, childXf, childOp, hasTrim, trimS, trimE, trimO, trimInd, depth + 1);
                }
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_FILL && geoEnd > geoStart) {
                evalTrack(w, h, w[sb + 1], frame, 0f, 0f, 0f);
                final int r = clampByte(tmpTrack[0] * 255f), g = clampByte(tmpTrack[1] * 255f), b = clampByte(tmpTrack[2] * 255f);
                final float fo = LottiePlayback.clamp(eval1d(w, h, w[sb + 2], frame, 100f) * 0.01f, 0f, 1f);
                final int a = clampByte(opacity * fo * 255f);
                if (a > 0) {
                    emitPaint(geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd, false,
                            (a << 24) | (r << 16) | (g << 8) | b, w[sb + 10] == 2, 0f, (byte) 1, (byte) 1, 4f);
                }
            } else if (kind == NvLottieFormatPolicy.LOTTIE_SHAPE_STROKE && geoEnd > geoStart) {
                evalTrack(w, h, w[sb + 1], frame, 0f, 0f, 0f);
                final int r = clampByte(tmpTrack[0] * 255f), g = clampByte(tmpTrack[1] * 255f), b = clampByte(tmpTrack[2] * 255f);
                final float so = LottiePlayback.clamp(eval1d(w, h, w[sb + 2], frame, 100f) * 0.01f, 0f, 1f);
                final float sw = Math.max(eval1d(w, h, w[sb + 3], frame, 1f), 0f) * LottieGeometry.approxScale(xf);
                final int a = clampByte(opacity * so * 255f);
                if (a > 0 && sw > 1e-4f) {
                    final int aux2 = w[sb + 10];
                    emitPaint(geoStart, geoEnd, hasTrim, trimS, trimE, trimO, trimInd, true,
                            (a << 24) | (r << 16) | (g << 8) | b, false, sw,
                            (byte) (aux2 & 0xF), (byte) ((aux2 >>> 4) & 0xF), Math.max((aux2 >>> 8) * 0.1f, 1f));
                }
            }
        }
        childLen = listBase;
        geoCmds.truncate(geoStart);
    }

    private void emitPaint(int gs, int ge, boolean hasTrim, float ts, float te, float to, boolean ind,
                           boolean isStroke, int argb, boolean eo, float sw, byte cap, byte join, float ml) {
        final int cs = pathCmds.count;
        if (hasTrim) {
            trimScratch.apply(geoCmds, gs, ge, ts, te, to, ind, trimmedCmds);
            pathCmds.appendSlice(trimmedCmds, 0, trimmedCmds.count);
        } else {
            pathCmds.appendSlice(geoCmds, gs, ge);
        }
        if (pathCmds.count > cs) {
            pushCmd(cs, pathCmds.count, isStroke, argb, eo, sw, cap, join, ml);
        }
    }

    private void readVertex(int[] w, LottiePlayback.Header h, int fo, int i, float[] out6) {
        final int b = h.offFloats + fo + i * 6;
        for (int c = 0; c < 6; c++) out6[c] = Float.intBitsToFloat(w[b + c]);
    }

    private void emitBezierSeg(float[] a, float[] b, float[] xf) {
        final boolean straight = Math.abs(a[4]) < 1e-5f && Math.abs(a[5]) < 1e-5f
                && Math.abs(b[2]) < 1e-5f && Math.abs(b[3]) < 1e-5f;
        if (straight) {
            geoCmds.lineTo(xf[0] * b[0] + xf[2] * b[1] + xf[4], xf[1] * b[0] + xf[3] * b[1] + xf[5]);
        } else {
            final float x1 = a[0] + a[4], y1 = a[1] + a[5];
            final float x2 = b[0] + b[2], y2 = b[1] + b[3];
            geoCmds.cubicTo(
                    xf[0] * x1 + xf[2] * y1 + xf[4], xf[1] * x1 + xf[3] * y1 + xf[5],
                    xf[0] * x2 + xf[2] * y2 + xf[4], xf[1] * x2 + xf[3] * y2 + xf[5],
                    xf[0] * b[0] + xf[2] * b[1] + xf[4], xf[1] * b[0] + xf[3] * b[1] + xf[5]);
        }
    }

    private void emitSinglePk(int[] w, LottiePlayback.Header h, int pkIdx, float[] xf) {
        final int pb = h.offPathKfs + pkIdx * NvLottieFormatPolicy.LOTTIE_PATH_KF_WORDS;
        final int n = w[pb + 1];
        if (n <= 0) return;
        final int fo = w[pb + 2];
        final boolean closed = (w[pb + 7] & 2) != 0;
        readVertex(w, h, fo, 0, tmpVf);
        geoCmds.moveTo(xf[0] * tmpVf[0] + xf[2] * tmpVf[1] + xf[4], xf[1] * tmpVf[0] + xf[3] * tmpVf[1] + xf[5]);
        final int segs = closed ? n : (n - 1);
        for (int i = 0; i < segs; i++) {
            readVertex(w, h, fo, i, tmpV0);
            readVertex(w, h, fo, (i + 1) % n, tmpV1);
            emitBezierSeg(tmpV0, tmpV1, xf);
        }
        if (closed) geoCmds.close();
    }

    private void emitPathKfs(int[] w, LottiePlayback.Header h, int firstPk, int cntPk, float frame, float[] xf) {
        if (cntPk <= 0 || firstPk + cntPk > h.pathKfCount) return;
        if (cntPk == 1) { emitSinglePk(w, h, firstPk, xf); return; }
        if (frame <= Float.intBitsToFloat(w[h.offPathKfs + firstPk * NvLottieFormatPolicy.LOTTIE_PATH_KF_WORDS])) {
            emitSinglePk(w, h, firstPk, xf); return;
        }
        final int lastIdx = firstPk + cntPk - 1;
        if (frame >= Float.intBitsToFloat(w[h.offPathKfs + lastIdx * NvLottieFormatPolicy.LOTTIE_PATH_KF_WORDS])) {
            emitSinglePk(w, h, lastIdx, xf); return;
        }
        int lo = 0, hi = cntPk - 1;
        while (lo + 1 < hi) {
            final int mid = (lo + hi) >>> 1;
            if (Float.intBitsToFloat(w[h.offPathKfs + (firstPk + mid) * NvLottieFormatPolicy.LOTTIE_PATH_KF_WORDS]) <= frame) lo = mid;
            else hi = mid;
        }
        final int idx0 = firstPk + lo, idx1 = idx0 + 1;
        final int p0b = h.offPathKfs + idx0 * NvLottieFormatPolicy.LOTTIE_PATH_KF_WORDS;
        final int p1b = h.offPathKfs + idx1 * NvLottieFormatPolicy.LOTTIE_PATH_KF_WORDS;
        final int n0 = w[p0b + 1], n1 = w[p1b + 1];
        final float ta = Float.intBitsToFloat(w[p0b]), tb = Float.intBitsToFloat(w[p1b]);
        if ((w[p0b + 7] & 1) != 0 || n0 <= 0 || n0 != n1 || Math.abs(tb - ta) <= 1e-6f) {
            emitSinglePk(w, h, idx0, xf); return;
        }
        final float u = LottiePlayback.clamp((frame - ta) / (tb - ta), 0f, 1f);
        final float e = LottieGeometry.solveEasing(u,
                Float.intBitsToFloat(w[p0b + 3]), Float.intBitsToFloat(w[p0b + 4]),
                Float.intBitsToFloat(w[p0b + 5]), Float.intBitsToFloat(w[p0b + 6]));
        final int fo0 = w[p0b + 2], fo1 = w[p1b + 2];
        final boolean closed = (w[p0b + 7] & 2) != 0;
        lerpVertex(w, h, fo0, fo1, 0, e, tmpVf);
        geoCmds.moveTo(xf[0] * tmpVf[0] + xf[2] * tmpVf[1] + xf[4], xf[1] * tmpVf[0] + xf[3] * tmpVf[1] + xf[5]);
        final int segs = closed ? n0 : (n0 - 1);
        for (int i = 0; i < segs; i++) {
            lerpVertex(w, h, fo0, fo1, i, e, tmpV0);
            lerpVertex(w, h, fo0, fo1, (i + 1) % n0, e, tmpV1);
            emitBezierSeg(tmpV0, tmpV1, xf);
        }
        if (closed) geoCmds.close();
    }

    private void lerpVertex(int[] w, LottiePlayback.Header h, int fo0, int fo1, int i, float e, float[] out6) {
        final int b0 = h.offFloats + fo0 + i * 6;
        final int b1 = h.offFloats + fo1 + i * 6;
        for (int c = 0; c < 6; c++) {
            final float a = Float.intBitsToFloat(w[b0 + c]);
            final float b = Float.intBitsToFloat(w[b1 + c]);
            out6[c] = a + (b - a) * e;
        }
    }

    private static int clampByte(float v) {
        return Math.max(0, Math.min(255, Math.round(v)));
    }
}
