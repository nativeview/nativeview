package io.github.nativeview.modules.lottie;

import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy;

/**
 * Package-private zero-allocation helper for keyframe track, Lottie 2.0 slot, gradient stop,
 * stroke dash, and morphed bezier path evaluation.
 */
final class TrackEval {
    private static final long KEY_COLOR_PRIMARY = Key64.of("color.primary").value();

    final float[] tmpTrack = new float[4];
    final float[] tmpGradGeom = new float[6]; // sx, sy, ex, ey, fx, fy
    final int[] tmpDashRange = new int[2];
    float tmpDashOffset = 0f;

    private final float[] tmpV0 = new float[6];
    private final float[] tmpV1 = new float[6];
    private final float[] tmpVf = new float[6];
    private final float[] tmpSlot = new float[4];
    private final int[] tmpSlotKind = new int[1];

    private int[] activeSlotWords;
    private boolean activeHasPrimary;
    private int activePrimaryRgba;

    void beginFrame(int[] slotWords, boolean hasPrimaryColor, int primaryColorRgba) {
        this.activeSlotWords = slotWords;
        this.activeHasPrimary = hasPrimaryColor;
        this.activePrimaryRgba = primaryColorRgba;
    }

    void endFrame() {
        this.activeSlotWords = null;
    }

    private static boolean slotKindMatches(int expectedKind, int entryKind, int trackDims) {
        if (trackDims >= 3) {
            return (expectedKind == NvLottieFormatPolicy.LOTTIE_SLOT_COLOR
                            || expectedKind == NvLottieFormatPolicy.LOTTIE_SLOT_VEC4)
                    && (entryKind == NvLottieFormatPolicy.LOTTIE_SLOT_COLOR
                            || entryKind == NvLottieFormatPolicy.LOTTIE_SLOT_VEC4);
        }
        if (trackDims == 2) {
            return expectedKind == NvLottieFormatPolicy.LOTTIE_SLOT_VEC2
                    && entryKind == NvLottieFormatPolicy.LOTTIE_SLOT_VEC2;
        }
        return expectedKind == NvLottieFormatPolicy.LOTTIE_SLOT_SCALAR
                && entryKind == NvLottieFormatPolicy.LOTTIE_SLOT_SCALAR;
    }

    boolean evalTrack(
            int[] w, LottiePlayback.Header h, int tid, float frame,
            float d0, float d1, float d2, float d3, boolean allowSlot) {
        tmpTrack[0] = d0; tmpTrack[1] = d1; tmpTrack[2] = d2; tmpTrack[3] = d3;
        if (tid == NvLottieFormatPolicy.LOTTIE_NONE_INDEX || tid < 0 || tid >= h.trackCount) return false;
        final int tb = h.offTracks + tid * NvLottieFormatPolicy.LOTTIE_TRACK_WORDS;
        final int dims = Math.min(w[tb], 4);
        if (allowSlot) {
            final int slotIdx = w[tb + 3];
            if (slotIdx != NvLottieFormatPolicy.LOTTIE_NONE_INDEX && slotIdx >= 0 && slotIdx < h.slotCount) {
                final int sb = h.offSlots + slotIdx * NvLottieFormatPolicy.LOTTIE_SLOT_WORDS;
                final long slotKey = (w[sb] & 0xFFFFFFFFL) | ((w[sb + 1] & 0xFFFFFFFFL) << 32);
                final int expectedKind = w[sb + 2];
                if (activeSlotWords != null
                        && LottiePlayback.findSlotOverride(activeSlotWords, slotKey, tmpSlot, tmpSlotKind)
                        && slotKindMatches(expectedKind, tmpSlotKind[0], dims)) {
                    System.arraycopy(tmpSlot, 0, tmpTrack, 0, 4);
                    final int ek = tmpSlotKind[0];
                    return ek == NvLottieFormatPolicy.LOTTIE_SLOT_COLOR
                            || ek == NvLottieFormatPolicy.LOTTIE_SLOT_VEC4;
                }
                if (activeHasPrimary
                        && slotKey == KEY_COLOR_PRIMARY
                        && dims >= 3
                        && (expectedKind == NvLottieFormatPolicy.LOTTIE_SLOT_COLOR
                                || expectedKind == NvLottieFormatPolicy.LOTTIE_SLOT_VEC4)) {
                    tmpTrack[0] = Rgba.r(activePrimaryRgba) / 255f;
                    tmpTrack[1] = Rgba.g(activePrimaryRgba) / 255f;
                    tmpTrack[2] = Rgba.b(activePrimaryRgba) / 255f;
                    tmpTrack[3] = Rgba.a(activePrimaryRgba) / 255f;
                    return true;
                }
                final int defTrack = w[sb + 3];
                if (defTrack != NvLottieFormatPolicy.LOTTIE_NONE_INDEX
                        && defTrack != tid
                        && defTrack >= 0
                        && defTrack < h.trackCount) {
                    return evalTrack(w, h, defTrack, frame, d0, d1, d2, d3, false);
                }
            }
        }
        final int first = w[tb + 1];
        final int kfc = w[tb + 2];
        if (kfc == 0) {
            for (int i = 0; i < dims; i++) tmpTrack[i] = Float.intBitsToFloat(w[h.offFloats + first + i]);
            return dims >= 4;
        }
        final int fkb = h.offKeyframes + first * NvLottieFormatPolicy.LOTTIE_KEYFRAME_WORDS;
        if (frame <= Float.intBitsToFloat(w[fkb]) || kfc == 1) {
            final int vo = w[fkb + 1];
            for (int i = 0; i < dims; i++) tmpTrack[i] = Float.intBitsToFloat(w[h.offFloats + vo + i]);
            return dims >= 4;
        }
        final int lkb = h.offKeyframes + (first + kfc - 1) * NvLottieFormatPolicy.LOTTIE_KEYFRAME_WORDS;
        if (frame >= Float.intBitsToFloat(w[lkb])) {
            final int vo = w[lkb + 1];
            for (int i = 0; i < dims; i++) tmpTrack[i] = Float.intBitsToFloat(w[h.offFloats + vo + i]);
            return dims >= 4;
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
            return dims >= 4;
        }
        final float u = LottiePlayback.clamp((frame - ta) / (tbT - ta), 0f, 1f);
        final float e = LottieGeometry.solveEasing(u,
                Float.intBitsToFloat(w[k0 + 2]), Float.intBitsToFloat(w[k0 + 3]),
                Float.intBitsToFloat(w[k0 + 4]), Float.intBitsToFloat(w[k0 + 5]));
        for (int i = 0; i < dims; i++) {
            tmpTrack[i] = lerpBits(w[h.offFloats + vo0 + i], w[h.offFloats + vo1 + i], e);
        }
        return dims >= 4;
    }

    float eval1d(int[] w, LottiePlayback.Header h, int tid, float frame, float def) {
        evalTrack(w, h, tid, frame, def, 0f, 0f, 0f, true);
        return tmpTrack[0];
    }

    void evalColor(int[] w, LottiePlayback.Header h, int tid, float frame) {
        final boolean hasAlpha = evalTrack(w, h, tid, frame, 0f, 0f, 0f, 1f, true);
        if (!hasAlpha) tmpTrack[3] = 1f;
    }

    void evalGradientGeometry(
            int[] w, LottiePlayback.Header h, boolean radial,
            int startTrack, int endTrack, int hlLenTrack, int hlAngleTrack,
            float frame, float[] xf) {
        evalTrack(w, h, startTrack, frame, 0f, 0f, 0f, 0f, true);
        final float sx = tmpTrack[0], sy = tmpTrack[1];
        evalTrack(w, h, endTrack, frame, 100f, 0f, 0f, 0f, true);
        final float ex = tmpTrack[0], ey = tmpTrack[1];
        float fx = sx, fy = sy;
        if (radial && hlLenTrack != NvLottieFormatPolicy.LOTTIE_NONE_INDEX) {
            final float dx = ex - sx, dy = ey - sy;
            final float radius = (float) Math.hypot(dx, dy);
            final float hlPct = LottiePlayback.clamp(eval1d(w, h, hlLenTrack, frame, 0f), -99f, 99f) * 0.01f;
            if (radius > 1e-5f && Math.abs(hlPct) > 1e-5f) {
                final double ang = Math.atan2(dy, dx) + Math.toRadians(eval1d(w, h, hlAngleTrack, frame, 0f));
                fx = sx + (float) Math.cos(ang) * radius * hlPct;
                fy = sy + (float) Math.sin(ang) * radius * hlPct;
            }
        }
        float gx0 = xf[0] * sx + xf[2] * sy + xf[4];
        float gy0 = xf[1] * sx + xf[3] * sy + xf[5];
        float gx1 = xf[0] * ex + xf[2] * ey + xf[4];
        float gy1 = xf[1] * ex + xf[3] * ey + xf[5];
        float gfx = xf[0] * fx + xf[2] * fy + xf[4];
        float gfy = xf[1] * fx + xf[3] * fy + xf[5];
        if (radial) {
            final float r = (float) Math.hypot(gx1 - gx0, gy1 - gy0);
            final float fdx = gfx - gx0;
            final float fdy = gfy - gy0;
            final float fd = (float) Math.hypot(fdx, fdy);
            final float maxFd = 0.99f * r;
            if (r <= 1e-5f) {
                gfx = gx0;
                gfy = gy0;
            } else if (fd > maxFd && fd > 1e-5f) {
                final float sc = maxFd / fd;
                gfx = gx0 + fdx * sc;
                gfy = gy0 + fdy * sc;
            }
        }
        tmpGradGeom[0] = gx0;
        tmpGradGeom[1] = gy0;
        tmpGradGeom[2] = gx1;
        tmpGradGeom[3] = gy1;
        tmpGradGeom[4] = gfx;
        tmpGradGeom[5] = gfy;
    }

    int evalGradientStops(LottieEvaluator out, int[] w, LottiePlayback.Header h, int gradIdx, float frame, float opMul) {
        final int stopStart = out.gradStopCount;
        if (gradIdx < 0 || gradIdx >= h.gradientCount) return stopStart;
        final int gb = h.offGradients + gradIdx * NvLottieFormatPolicy.LOTTIE_GRADIENT_WORDS;
        final int sc = w[gb];
        final int first = w[gb + 1];
        final int kfc = w[gb + 2];
        if (sc <= 0 || sc > NvLottieFormatPolicy.LOTTIE_MAX_GRADIENT_STOPS) return stopStart;
        if (kfc == 0) {
            emitStaticStops(out, w, h, first, sc, opMul);
            return stopStart;
        }
        final int fkb = h.offKeyframes + first * NvLottieFormatPolicy.LOTTIE_KEYFRAME_WORDS;
        if (frame <= Float.intBitsToFloat(w[fkb]) || kfc == 1) {
            emitStaticStops(out, w, h, w[fkb + 1], sc, opMul);
            return stopStart;
        }
        final int lkb = h.offKeyframes + (first + kfc - 1) * NvLottieFormatPolicy.LOTTIE_KEYFRAME_WORDS;
        if (frame >= Float.intBitsToFloat(w[lkb])) {
            emitStaticStops(out, w, h, w[lkb + 1], sc, opMul);
            return stopStart;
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
            emitStaticStops(out, w, h, vo0, sc, opMul);
            return stopStart;
        }
        final float u = LottiePlayback.clamp((frame - ta) / (tbT - ta), 0f, 1f);
        final float e = LottieGeometry.solveEasing(u,
                Float.intBitsToFloat(w[k0 + 2]), Float.intBitsToFloat(w[k0 + 3]),
                Float.intBitsToFloat(w[k0 + 4]), Float.intBitsToFloat(w[k0 + 5]));
        for (int i = 0; i < sc; i++) {
            final int b0 = h.offFloats + vo0 + i * 5;
            final int b1 = h.offFloats + vo1 + i * 5;
            out.pushGradStop(
                    lerpBits(w[b0], w[b1], e),
                    lerpBits(w[b0 + 1], w[b1 + 1], e),
                    lerpBits(w[b0 + 2], w[b1 + 2], e),
                    lerpBits(w[b0 + 3], w[b1 + 3], e),
                    lerpBits(w[b0 + 4], w[b1 + 4], e),
                    opMul);
        }
        return stopStart;
    }

    private static void emitStaticStops(LottieEvaluator out, int[] w, LottiePlayback.Header h, int floatOff, int sc, float opMul) {
        for (int i = 0; i < sc; i++) {
            final int b = h.offFloats + floatOff + i * 5;
            out.pushGradStop(
                    Float.intBitsToFloat(w[b]),
                    Float.intBitsToFloat(w[b + 1]),
                    Float.intBitsToFloat(w[b + 2]),
                    Float.intBitsToFloat(w[b + 3]),
                    Float.intBitsToFloat(w[b + 4]),
                    opMul);
        }
    }

    void evalDashes(
            LottieEvaluator out, int[] w, LottiePlayback.Header h,
            int firstDash, int count, int dashOffsetTrack, float frame, float scale) {
        tmpDashRange[0] = 0;
        tmpDashRange[1] = 0;
        tmpDashOffset = 0f;
        if (count <= 0 || firstDash < 0 || firstDash + count > h.dashCount) return;
        final int start = out.dashCount;
        float sum = 0f;
        for (int i = 0; i < count; i++) {
            final int db = h.offDashes + (firstDash + i) * NvLottieFormatPolicy.LOTTIE_DASH_WORDS;
            final float val = Math.max(eval1d(w, h, w[db + 1], frame, 0f) * scale, 0f);
            sum += val;
            out.pushDash(val);
        }
        if (sum <= 1e-4f) {
            out.dashCount = start;
            return;
        }
        final int rawLen = out.dashCount - start;
        if ((rawLen & 1) != 0) {
            for (int i = 0; i < rawLen; i++) out.pushDash(out.dashFloats[start + i]);
        }
        tmpDashRange[0] = start;
        tmpDashRange[1] = out.dashCount;
        tmpDashOffset = eval1d(w, h, dashOffsetTrack, frame, 0f) * scale;
    }

    void emitPathKfs(LottieGeometry.PathBuf geoCmds, int[] w, LottiePlayback.Header h, int firstPk, int cntPk, float frame, float[] xf) {
        if (cntPk <= 0 || firstPk + cntPk > h.pathKfCount) return;
        if (cntPk == 1) { emitSinglePk(geoCmds, w, h, firstPk, xf); return; }
        if (frame <= Float.intBitsToFloat(w[h.offPathKfs + firstPk * NvLottieFormatPolicy.LOTTIE_PATH_KF_WORDS])) {
            emitSinglePk(geoCmds, w, h, firstPk, xf); return;
        }
        final int lastIdx = firstPk + cntPk - 1;
        if (frame >= Float.intBitsToFloat(w[h.offPathKfs + lastIdx * NvLottieFormatPolicy.LOTTIE_PATH_KF_WORDS])) {
            emitSinglePk(geoCmds, w, h, lastIdx, xf); return;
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
            emitSinglePk(geoCmds, w, h, idx0, xf); return;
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
            emitBezierSeg(geoCmds, tmpV0, tmpV1, xf);
        }
        if (closed) geoCmds.close();
    }

    private void emitSinglePk(LottieGeometry.PathBuf geoCmds, int[] w, LottiePlayback.Header h, int pkIdx, float[] xf) {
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
            emitBezierSeg(geoCmds, tmpV0, tmpV1, xf);
        }
        if (closed) geoCmds.close();
    }

    private static void emitBezierSeg(LottieGeometry.PathBuf geoCmds, float[] a, float[] b, float[] xf) {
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

    private static void readVertex(int[] w, LottiePlayback.Header h, int fo, int i, float[] out6) {
        final int b = h.offFloats + fo + i * 6;
        for (int c = 0; c < 6; c++) out6[c] = Float.intBitsToFloat(w[b + c]);
    }

    private static void lerpVertex(int[] w, LottiePlayback.Header h, int fo0, int fo1, int i, float e, float[] out6) {
        final int b0 = h.offFloats + fo0 + i * 6;
        final int b1 = h.offFloats + fo1 + i * 6;
        for (int c = 0; c < 6; c++) out6[c] = lerpBits(w[b0 + c], w[b1 + c], e);
    }

    static float lerpBits(int bitsA, int bitsB, float t) {
        final float a = Float.intBitsToFloat(bitsA);
        return a + (Float.intBitsToFloat(bitsB) - a) * t;
    }

    static int clampByte(float v) {
        return Math.max(0, Math.min(255, Math.round(v)));
    }
}
